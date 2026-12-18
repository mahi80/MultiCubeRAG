use crate::{Catalog, IndexConfig, QueryRequest, RetrievalPlan, SelectedIndex};
use uuid::Uuid;

fn has_term(haystack: &str, term: &str) -> bool {
    haystack.to_lowercase().contains(&term.to_lowercase())
}

/// Select indexes from the configured inventory; never synthesizes index names.
/// Explicit release requests are strict by default. When compare_releases is true,
/// all enabled releases for the resolved product are eligible for comparison.
pub fn plan_query(catalog: &Catalog, request: &QueryRequest) -> RetrievalPlan {
    let q = request.query.to_lowercase();
    let mut candidates: Vec<(&IndexConfig, String)> = Vec::new();

    for idx in catalog.indexes.iter().filter(|i| i.enabled) {
        let product_match = request.product.as_ref().map(|p| {
            has_term(&idx.product, p) || idx.aliases.iter().any(|a| has_term(a, p))
                || has_term(p, &idx.product)
        }).unwrap_or_else(|| {
            has_term(&q, &idx.product) || idx.aliases.iter().any(|a| has_term(&q, a))
                || idx.routing_keywords.iter().any(|k| has_term(&q, k))
        });
        if !product_match { continue; }

        let release_match = match request.release.as_deref() {
            Some(_) if request.compare_releases => true,
            Some(release) => idx.release == release || idx.release == "*",
            None => true,
        };
        if !release_match { continue; }

        if idx.kind == "patch" && !(request.include_patches || has_term(&q, "patch") || has_term(&q, "hotfix") || has_term(&q, "custom")) {
            continue;
        }
        let reason = if idx.kind == "patch" { "patch/custom content requested or explicitly enabled" }
            else if request.compare_releases && request.release.is_some() { "release comparison: configured product release" }
            else if request.release.as_deref() == Some(idx.release.as_str()) { "requested product release" }
            else if idx.release == "*" { "release-independent product documentation" }
            else { "product/domain relevance" };
        candidates.push((idx, reason.to_string()));
    }

    candidates.sort_by(|(a,_),(b,_)| b.priority.cmp(&a.priority).then_with(|| a.release.cmp(&b.release)).then_with(|| a.name.cmp(&b.name)));
    let selected_indexes = candidates.into_iter().map(|(i, reason)| SelectedIndex {
        name: i.name.clone(), product: i.product.clone(), release: i.release.clone(),
        kind: i.kind.clone(), reason
    }).collect();

    RetrievalPlan {
        plan_id: Uuid::new_v4(),
        selected_indexes,
        explanation: if request.compare_releases && request.release.is_some() {
            "Configuration-driven routing across all enabled releases for the resolved product. Only configured catalog entries are eligible.".into()
        } else {
            "Configuration-driven routing. Only enabled catalog entries are eligible; explicit release scope is preserved.".into()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let yaml = r#"
defaults:
  candidates_per_index: 10
  final_top_k: 5
  cross_index_rrf_k: 60
indexes:
  - name: nx-2506
    product: NX
    release: "2506"
    kind: base
    enabled: true
    priority: 10
    aliases: ["NX"]
    fields: { id: chunk_id, text: content }
  - name: nx-2612
    product: NX
    release: "2612"
    kind: base
    enabled: true
    priority: 10
    aliases: ["NX"]
    fields: { id: chunk_id, text: content }
  - name: nx-wildcard
    product: NX
    release: "*"
    kind: base
    enabled: true
    priority: 5
    aliases: ["NX"]
    fields: { id: chunk_id, text: content }
  - name: tc-2612
    product: Teamcenter
    release: "2612"
    kind: base
    enabled: true
    priority: 10
    aliases: ["TC"]
    fields: { id: chunk_id, text: content }
"#;
        serde_yaml::from_str(yaml).unwrap()
    }

    fn request(compare_releases: bool) -> QueryRequest {
        QueryRequest {
            query: "NX assembly".into(),
            product: Some("NX".into()),
            release: Some("2612".into()),
            top_k: Some(5),
            compare_releases,
            include_patches: false,
        }
    }

    #[test]
    fn explicit_release_is_strict_by_default() {
        let plan = plan_query(&catalog(), &request(false));
        let names: Vec<_> = plan.selected_indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["nx-2612", "nx-wildcard"]);
    }

    #[test]
    fn compare_releases_selects_all_configured_releases_for_product() {
        let plan = plan_query(&catalog(), &request(true));
        let names: Vec<_> = plan.selected_indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["nx-2506", "nx-2612", "nx-wildcard"]);
        assert!(!names.contains(&"tc-2612"));
    }
}
