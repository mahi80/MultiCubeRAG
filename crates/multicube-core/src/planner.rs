//! Routing: product + release from the payload pick the primary index; an optional
//! client routing rule adds more indexes; client and request include/exclude
//! filters become one OData `$filter` per index. Nothing is inferred from query text.

use crate::config::{norm, ClientConfig, FilterScope, IndexDef};
use crate::{IndexRole, QueryRequest, RetrievalPlan, SelectedIndex, SkippedIndex};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use uuid::Uuid;

const MAX_FILTER_VALUES: usize = 100;
const MAX_VALUE_LEN: usize = 512;
const MAX_TOP_K: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// Request is malformed (HTTP 400).
    InvalidRequest(String),
    /// No enabled index is configured for the product/release (HTTP 404).
    NotConfigured(String),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::InvalidRequest(m) | PlanError::NotConfigured(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for PlanError {}

fn bad(msg: impl Into<String>) -> PlanError {
    PlanError::InvalidRequest(msg.into())
}

/// Include constraints intersect (each one narrows); excludes union. Exclude beats include.
#[derive(Default, Debug)]
struct FieldFilter {
    includes: Vec<BTreeSet<String>>,
    excludes: BTreeSet<String>,
}

impl FieldFilter {
    fn add(&mut self, include: &[String], exclude: &[String]) {
        if !include.is_empty() {
            self.includes.push(include.iter().cloned().collect());
        }
        self.excludes.extend(exclude.iter().cloned());
    }

    /// Some(set) when an include constraint exists (set may be empty = nothing allowed).
    fn effective_include(&self) -> Option<BTreeSet<String>> {
        let mut iter = self.includes.iter();
        let first = iter.next()?.clone();
        let intersected = iter.fold(first, |acc, s| acc.intersection(s).cloned().collect());
        Some(intersected.difference(&self.excludes).cloned().collect())
    }
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn in_list(var: &str, values: &BTreeSet<String>) -> String {
    let joined = values
        .iter()
        .map(|v| v.replace('\'', "''"))
        .collect::<Vec<_>>()
        .join("|");
    format!("search.in({var}, '{joined}', '|')")
}

fn membership(idx: &IndexDef, field: &str, values: &BTreeSet<String>) -> String {
    if idx.collection_fields.iter().any(|c| c == field) {
        format!("{field}/any(v: {})", in_list("v", values))
    } else {
        in_list(field, values)
    }
}

fn validate_values(field: &str, values: &[String]) -> Result<(), PlanError> {
    if values.len() > MAX_FILTER_VALUES {
        return Err(bad(format!(
            "filter on {field} has more than {MAX_FILTER_VALUES} values"
        )));
    }
    for v in values {
        if v.trim().is_empty() || v.len() > MAX_VALUE_LEN {
            return Err(bad(format!(
                "filter on {field} has an empty or over-long value"
            )));
        }
        if v.contains('|') {
            return Err(bad(format!(
                "filter values on {field} must not contain '|'"
            )));
        }
    }
    Ok(())
}

fn select_primary<'a>(
    config: &'a ClientConfig,
    req: &QueryRequest,
) -> Result<&'a IndexDef, PlanError> {
    let product = norm(&req.product);
    let candidates: Vec<&IndexDef> = config
        .indexes
        .iter()
        .filter(|i| i.enabled && norm(&i.product) == product)
        .collect();
    if candidates.is_empty() {
        return Err(PlanError::NotConfigured(format!(
            "no index configured for product {}",
            req.product
        )));
    }
    let wildcard = candidates.iter().find(|i| i.release == "*").copied();
    match req.release.as_deref() {
        Some(release) => candidates
            .iter()
            .find(|i| norm(&i.release) == norm(release))
            .copied()
            .or(wildcard)
            .ok_or_else(|| {
                PlanError::NotConfigured(format!(
                    "no index configured for {} release {}",
                    req.product, release
                ))
            }),
        None => match (wildcard, candidates.len()) {
            (Some(w), _) => Ok(w),
            (None, 1) => Ok(candidates[0]),
            (None, _) => Err(bad(format!(
                "{} has several release indexes; release is required",
                req.product
            ))),
        },
    }
}

pub fn plan_query(config: &ClientConfig, req: &QueryRequest) -> Result<RetrievalPlan, PlanError> {
    if req.query.trim().is_empty() {
        return Err(bad("query must contain non-whitespace text"));
    }
    if req.product.trim().is_empty() {
        return Err(bad("product is required"));
    }
    let top_k = req.top_k.unwrap_or(config.defaults.final_top_k);
    if top_k == 0 || top_k > MAX_TOP_K {
        return Err(bad(format!("top_k must be between 1 and {MAX_TOP_K}")));
    }

    let primary = select_primary(config, req)?;
    let mut warnings = Vec::new();
    let mut skipped = Vec::new();

    // Release-specific routing rule wins over a product-wide one. No rule = primary only.
    let product = norm(&req.product);
    let release = req.release.as_deref().map(norm);
    let rule = config
        .routing
        .iter()
        .find(|r| {
            norm(&r.product) == product
                && r.release.as_deref().map(norm) == release
                && release.is_some()
        })
        .or_else(|| {
            config
                .routing
                .iter()
                .find(|r| norm(&r.product) == product && r.release.is_none())
        });

    let mut chosen: Vec<(&IndexDef, IndexRole)> = vec![(primary, IndexRole::Primary)];
    if let Some(rule) = rule {
        for id in &rule.additional_indexes {
            let idx = config.index(id).expect("validated at load");
            if chosen.iter().any(|(c, _)| c.id == idx.id) {
                continue;
            }
            if !idx.enabled {
                skipped.push(SkippedIndex {
                    id: idx.id.clone(),
                    reason: "index disabled in client config".into(),
                });
                continue;
            }
            chosen.push((idx, IndexRole::Additional));
        }
    }

    // Collect include/exclude constraints per (index id, field).
    let mut per_index: BTreeMap<String, BTreeMap<String, FieldFilter>> = BTreeMap::new();

    for rule in &config.filters {
        if rule.product.as_deref().is_some_and(|p| norm(p) != product) {
            continue;
        }
        for (idx, _) in &chosen {
            let applies = match rule.scope {
                FilterScope::Index => rule.index.as_deref() == Some(idx.id.as_str()),
                FilterScope::All => idx.filterable_fields.contains(&rule.field),
            };
            if applies {
                per_index
                    .entry(idx.id.clone())
                    .or_default()
                    .entry(rule.field.clone())
                    .or_default()
                    .add(&rule.include, &rule.exclude);
            }
        }
    }

    for f in &req.filters {
        if f.include.is_empty() && f.exclude.is_empty() {
            return Err(bad(format!(
                "filter on {} has neither include nor exclude",
                f.field
            )));
        }
        validate_values(&f.field, &f.include)?;
        validate_values(&f.field, &f.exclude)?;
        let scope = match f.scope.as_deref().map(norm).as_deref() {
            None | Some("index") => FilterScope::Index,
            Some("all") => FilterScope::All,
            Some(other) => return Err(bad(format!("unknown filter scope {other}"))),
        };
        match scope {
            FilterScope::Index => {
                let id = f.index.as_deref().ok_or_else(|| {
                    bad(format!(
                        "filter on {} needs `index` (or scope \"all\")",
                        f.field
                    ))
                })?;
                let idx = config
                    .index(id)
                    .ok_or_else(|| bad(format!("filter names unknown index {id}")))?;
                if !idx.filterable_fields.contains(&f.field) {
                    return Err(bad(format!(
                        "field {} is not filterable on index {id}",
                        f.field
                    )));
                }
                if !chosen.iter().any(|(c, _)| c.id == id) {
                    warnings.push(format!(
                        "filter for index {id} ignored: index not searched for this product"
                    ));
                    continue;
                }
                per_index
                    .entry(id.to_string())
                    .or_default()
                    .entry(f.field.clone())
                    .or_default()
                    .add(&f.include, &f.exclude);
            }
            FilterScope::All => {
                for (idx, _) in &chosen {
                    if idx.filterable_fields.contains(&f.field) {
                        per_index
                            .entry(idx.id.clone())
                            .or_default()
                            .entry(f.field.clone())
                            .or_default()
                            .add(&f.include, &f.exclude);
                    } else {
                        warnings.push(format!(
                            "field {} not filterable on index {}; filter not applied there",
                            f.field, idx.id
                        ));
                    }
                }
            }
        }
    }

    let mut selected = Vec::new();
    'indexes: for (idx, role) in chosen {
        let mut clauses = Vec::new();

        if role == IndexRole::Primary && idx.release_filter {
            if let (Some(field), Some(rel)) =
                (idx.fields.release.as_deref(), req.release.as_deref())
            {
                clauses.push(format!("{field} eq {}", quote(rel)));
            }
        }
        if let (Some(field), Some(lang)) = (idx.fields.language.as_deref(), req.language.as_deref())
        {
            if idx.filterable_fields.iter().any(|f| f == field) {
                clauses.push(format!("{field} eq {}", quote(lang)));
            }
        }

        if let Some(fields) = per_index.get(&idx.id) {
            for (field, filter) in fields {
                if let Some(include) = filter.effective_include() {
                    if include.is_empty() {
                        skipped.push(SkippedIndex {
                            id: idx.id.clone(),
                            reason: format!(
                                "include/exclude filters on {field} leave nothing to search"
                            ),
                        });
                        continue 'indexes;
                    }
                    clauses.push(membership(idx, field, &include));
                } else if !filter.excludes.is_empty() {
                    clauses.push(format!("not {}", membership(idx, field, &filter.excludes)));
                }
            }
        }

        selected.push(SelectedIndex {
            id: idx.id.clone(),
            azure_index: idx.azure_index.clone(),
            product: idx.product.clone(),
            release: idx.release.clone(),
            role,
            odata_filter: if clauses.is_empty() {
                None
            } else {
                Some(
                    clauses
                        .into_iter()
                        .map(|c| format!("({c})"))
                        .collect::<Vec<_>>()
                        .join(" and "),
                )
            },
        });
    }

    Ok(RetrievalPlan {
        plan_id: Uuid::new_v4(),
        client_id: config.client_id.clone(),
        product: primary.product.clone(),
        release: req.release.clone(),
        candidates_per_index: config.defaults.candidates_per_index,
        final_top_k: top_k,
        selected_indexes: selected,
        skipped_indexes: skipped,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RequestFilter;

    const YAML: &str = r#"
client_id: siemens
defaults: { candidates_per_index: 20, final_top_k: 10 }
indexes:
  - id: designcenter
    azure_index: dc-index
    product: Designcenter
    release: "*"
    release_filter: true
    fields: { chunk_id: chunk_id, content: content, book_title: book_title, release: sc_release_version, language: language }
    filterable_fields: [book_title, sc_release_version, language, application]
    collection_fields: [application]
  - id: nx-2612
    azure_index: nx-2612-index
    product: NX
    release: "2612"
    fields: { chunk_id: chunk_id, content: content, book_title: book_title, language: language }
    filterable_fields: [book_title, language]
  - id: nx-2506
    azure_index: nx-2506-index
    product: NX
    release: "2506"
    fields: { chunk_id: chunk_id, content: content }
  - id: kb
    azure_index: kb-index
    product: KB
    release: "*"
    fields: { chunk_id: chunk_id, content: content, book_title: book_title }
    filterable_fields: [book_title]
  - id: sxa
    azure_index: sxa-index
    product: SXA
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
  - id: polarion
    azure_index: polarion-index
    product: Polarion
    release: "*"
    enabled: false
    fields: { chunk_id: chunk_id, content: content }
  - id: teamcenter
    azure_index: tc-index
    product: Teamcenter
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
routing:
  - product: Designcenter
    additional_indexes: [nx-2612, sxa, kb, polarion]
  - product: Designcenter
    release: "2506"
    additional_indexes: [nx-2506, kb]
filters:
  - scope: index
    index: kb
    field: book_title
    exclude: ["Legacy Guide"]
"#;

    fn config() -> ClientConfig {
        ClientConfig::from_yaml(YAML).unwrap()
    }

    fn req(product: &str, release: Option<&str>) -> QueryRequest {
        QueryRequest {
            query: "procurement in BOM".into(),
            product: product.into(),
            release: release.map(Into::into),
            top_k: None,
            language: None,
            filters: vec![],
        }
    }

    fn ids(plan: &RetrievalPlan) -> Vec<&str> {
        plan.selected_indexes
            .iter()
            .map(|i| i.id.as_str())
            .collect()
    }

    fn filter_of<'a>(plan: &'a RetrievalPlan, id: &str) -> Option<&'a str> {
        plan.selected_indexes
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.odata_filter.as_deref())
    }

    #[test]
    fn product_without_rule_searches_only_its_own_index() {
        let plan = plan_query(&config(), &req("Teamcenter", Some("2612"))).unwrap();
        assert_eq!(ids(&plan), vec!["teamcenter"]);
    }

    #[test]
    fn product_with_rule_adds_configured_indexes_in_order_and_skips_disabled() {
        let plan = plan_query(&config(), &req("Designcenter", Some("2612"))).unwrap();
        assert_eq!(ids(&plan), vec!["designcenter", "nx-2612", "sxa", "kb"]);
        assert_eq!(plan.selected_indexes[0].role, IndexRole::Primary);
        assert_eq!(plan.skipped_indexes[0].id, "polarion");
    }

    #[test]
    fn release_specific_rule_wins_over_product_wide_rule() {
        let plan = plan_query(&config(), &req("Designcenter", Some("2506"))).unwrap();
        assert_eq!(ids(&plan), vec!["designcenter", "nx-2506", "kb"]);
    }

    #[test]
    fn query_text_never_selects_a_product() {
        let mut r = req("Teamcenter", None);
        r.query = "How do I fetch the latest NX sketch from Designcenter?".into();
        assert_eq!(ids(&plan_query(&config(), &r).unwrap()), vec!["teamcenter"]);
    }

    #[test]
    fn product_match_is_exact_not_substring() {
        let err = plan_query(&config(), &req("N", None)).unwrap_err();
        assert!(matches!(err, PlanError::NotConfigured(_)));
    }

    #[test]
    fn release_filter_applies_only_to_primary_multi_release_index() {
        let plan = plan_query(&config(), &req("Designcenter", Some("2612"))).unwrap();
        assert_eq!(
            filter_of(&plan, "designcenter"),
            Some("(sc_release_version eq '2612')")
        );
        assert_eq!(filter_of(&plan, "sxa"), None);
    }

    #[test]
    fn multi_release_product_without_release_is_rejected() {
        assert!(matches!(
            plan_query(&config(), &req("NX", None)),
            Err(PlanError::InvalidRequest(_))
        ));
    }

    #[test]
    fn client_exclude_applies_per_index_by_default() {
        let plan = plan_query(&config(), &req("Designcenter", Some("2612"))).unwrap();
        assert_eq!(
            filter_of(&plan, "kb"),
            Some("(not search.in(book_title, 'Legacy Guide', '|'))")
        );
        assert_eq!(filter_of(&plan, "nx-2612"), None);
    }

    #[test]
    fn request_include_and_exclude_build_odata_and_exclude_wins() {
        let mut r = req("Designcenter", Some("2612"));
        r.filters = vec![RequestFilter {
            field: "book_title".into(),
            include: vec![
                "BOM Guide".into(),
                "Procurement Guide".into(),
                "Legacy Guide".into(),
            ],
            exclude: vec![],
            scope: None,
            index: Some("kb".into()),
        }];
        let plan = plan_query(&config(), &r).unwrap();
        assert_eq!(
            filter_of(&plan, "kb"),
            Some("(search.in(book_title, 'BOM Guide|Procurement Guide', '|'))")
        );
    }

    #[test]
    fn request_cannot_reinclude_client_excluded_title_and_empty_result_skips_index() {
        let mut r = req("Designcenter", Some("2612"));
        r.filters = vec![RequestFilter {
            field: "book_title".into(),
            include: vec!["Legacy Guide".into()],
            exclude: vec![],
            scope: None,
            index: Some("kb".into()),
        }];
        let plan = plan_query(&config(), &r).unwrap();
        assert!(!ids(&plan).contains(&"kb"));
        assert!(plan.skipped_indexes.iter().any(|s| s.id == "kb"));
    }

    #[test]
    fn scope_all_applies_where_filterable_and_warns_elsewhere() {
        let mut r = req("Designcenter", Some("2612"));
        r.filters = vec![RequestFilter {
            field: "book_title".into(),
            include: vec![],
            exclude: vec!["O'Brien Notes".into()],
            scope: Some("all".into()),
            index: None,
        }];
        let plan = plan_query(&config(), &r).unwrap();
        assert_eq!(
            filter_of(&plan, "nx-2612"),
            Some("(not search.in(book_title, 'O''Brien Notes', '|'))")
        );
        assert!(plan.warnings.iter().any(|w| w.contains("sxa")));
    }

    #[test]
    fn collection_fields_use_any() {
        let mut r = req("Designcenter", Some("2612"));
        r.filters = vec![RequestFilter {
            field: "application".into(),
            include: vec!["Modeling".into()],
            exclude: vec![],
            scope: None,
            index: Some("designcenter".into()),
        }];
        let plan = plan_query(&config(), &r).unwrap();
        assert_eq!(
            filter_of(&plan, "designcenter"),
            Some("(sc_release_version eq '2612') and (application/any(v: search.in(v, 'Modeling', '|')))")
        );
    }

    #[test]
    fn unsafe_filters_are_rejected() {
        let mut r = req("Designcenter", Some("2612"));
        r.filters = vec![RequestFilter {
            field: "content".into(),
            include: vec!["x".into()],
            exclude: vec![],
            scope: None,
            index: Some("kb".into()),
        }];
        assert!(matches!(
            plan_query(&config(), &r),
            Err(PlanError::InvalidRequest(_))
        ));
        r.filters[0].field = "book_title".into();
        r.filters[0].include = vec!["a|b".into()];
        assert!(matches!(
            plan_query(&config(), &r),
            Err(PlanError::InvalidRequest(_))
        ));
    }

    #[test]
    fn config_rejects_unknown_index_in_routing() {
        let bad = YAML.replace("[nx-2506, kb]", "[nx-9999]");
        assert!(ClientConfig::from_yaml(&bad).is_err());
    }
}
