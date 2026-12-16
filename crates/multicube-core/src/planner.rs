use crate::{Catalog, IndexConfig, QueryRequest, RetrievalPlan, SelectedIndex};
use uuid::Uuid;

fn has_term(haystack: &str, term: &str) -> bool {
    haystack.to_lowercase().contains(&term.to_lowercase())
}

/// Select indexes from the configured inventory; never synthesizes index names.
/// Explicit release requests are strict unless compare_releases is enabled.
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
            Some(release) if request.compare_releases => idx.release == release || idx.release == "*",
            Some(release) => idx.release == release || idx.release == "*",
            None => true,
        };
        if !release_match { continue; }

        if idx.kind == "patch" && !(request.include_patches || has_term(&q, "patch") || has_term(&q, "hotfix") || has_term(&q, "custom")) {
            continue;
        }
        let reason = if idx.kind == "patch" { "patch/custom content requested or explicitly enabled" }
            else if request.release.as_deref() == Some(idx.release.as_str()) { "requested product release" }
            else if idx.release == "*" { "release-independent product documentation" }
            else { "product/domain relevance" };
        candidates.push((idx, reason.to_string()));
    }

    // When product is explicit but no release-specific index exists, do not silently
    // route to a different numbered release. A wildcard index is allowed.
    candidates.sort_by(|(a,_),(b,_)| b.priority.cmp(&a.priority).then_with(|| a.name.cmp(&b.name)));
    let selected_indexes = candidates.into_iter().map(|(i, reason)| SelectedIndex {
        name: i.name.clone(), product: i.product.clone(), release: i.release.clone(),
        kind: i.kind.clone(), reason
    }).collect();

    RetrievalPlan {
        plan_id: Uuid::new_v4(),
        selected_indexes,
        explanation: "Configuration-driven routing. Only enabled catalog entries are eligible; explicit release scope is preserved.".into(),
    }
}
