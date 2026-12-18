use multicube_core::{SearchHit, SourceReference};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn stable_key(hit: &SearchHit) -> (String, String, String) {
    if hit.chunk_id.is_empty() || hit.document_id.is_none() {
        (
            hit.endpoint_id.clone(),
            String::new(),
            format!("rank:{}", hit.source_rank),
        )
    } else {
        (
            hit.source_id
                .clone()
                .unwrap_or_else(|| hit.index_name.clone()),
            hit.document_id.clone().unwrap_or_default(),
            hit.chunk_id.clone(),
        )
    }
}

fn as_source_reference(hit: &SearchHit, endpoint_id: &str, rank: usize) -> SourceReference {
    SourceReference {
        endpoint_id: endpoint_id.to_string(),
        index_name: hit.index_name.clone(),
        source_id: hit.source_id.clone(),
        document_id: hit.document_id.clone(),
        chunk_id: hit.chunk_id.clone(),
        original_content: hit.content.clone(),
        title: hit.title.clone(),
        url: hit.url.clone(),
        product: hit.product.clone(),
        release: hit.release.clone(),
        source_rank: rank,
        retrieval_score: hit.retrieval_score,
        reranker_score: hit.reranker_score,
        reranker_name: hit.reranker_name.clone(),
        endpoint_priority: hit.endpoint_priority,
        raw: hit.raw.clone(),
    }
}

/// Cross-endpoint RRF over lists that have already been ranked by their owning RAG services.
///
/// This function deliberately does not invoke Cohere and does not compare native scores.
/// It returns the complete deduplicated candidate pool; final Top-K selection is separate.
pub fn fuse_ranked_lists(lists: Vec<Vec<SearchHit>>, rrf_k: usize) -> Vec<SearchHit> {
    let mut merged: HashMap<(String, String, String), SearchHit> = HashMap::new();

    for list in lists {
        for (position, mut hit) in list.into_iter().enumerate() {
            if hit.endpoint_id.is_empty() {
                hit.endpoint_id = hit.index_name.clone();
            }
            let rank = if hit.source_rank > 0 {
                hit.source_rank
            } else {
                position + 1
            };
            hit.source_rank = rank;
            let endpoint_id = hit.endpoint_id.clone();
            let key = stable_key(&hit);
            let reference = as_source_reference(&hit, &endpoint_id, rank);

            match merged.get_mut(&key) {
                Some(existing) => {
                    if let Some(previous) = existing
                        .source_references
                        .iter_mut()
                        .find(|source| source.endpoint_id == endpoint_id)
                    {
                        if rank < previous.source_rank {
                            *previous = reference;
                        }
                    } else {
                        existing.source_references.push(reference);
                    }
                    existing.source_references.sort_by(|a, b| {
                        a.endpoint_priority
                            .cmp(&b.endpoint_priority)
                            .then(a.endpoint_id.cmp(&b.endpoint_id))
                            .then(a.source_rank.cmp(&b.source_rank))
                    });
                    // Never replace text with a longer or truncated variant. Canonical content
                    // is selected deterministically; every endpoint's exact text stays in refs.
                    if let Some(primary) = existing.source_references.first() {
                        existing.content = primary.original_content.clone();
                        existing.title = primary.title.clone();
                        existing.url = primary.url.clone();
                        existing.product = primary.product.clone();
                        existing.release = primary.release.clone();
                        existing.index_name = primary.index_name.clone();
                        existing.source_id = primary.source_id.clone();
                        existing.document_id = primary.document_id.clone();
                        existing.chunk_id = primary.chunk_id.clone();
                        existing.endpoint_id = primary.endpoint_id.clone();
                        existing.endpoint_priority = primary.endpoint_priority;
                        existing.source_rank = primary.source_rank;
                        existing.retrieval_score = primary.retrieval_score;
                        existing.reranker_score = primary.reranker_score;
                        existing.reranker_name = primary.reranker_name.clone();
                    }
                }
                None => {
                    hit.source_references = vec![reference];
                    hit.cross_index_rrf_score = 0.0;
                    merged.insert(key, hit);
                }
            }
        }
    }

    let mut values: Vec<SearchHit> = merged.into_values().collect();
    for hit in &mut values {
        let mut rank_by_endpoint: BTreeMap<&str, usize> = BTreeMap::new();
        for source in &hit.source_references {
            rank_by_endpoint
                .entry(source.endpoint_id.as_str())
                .and_modify(|rank| *rank = (*rank).min(source.source_rank))
                .or_insert(source.source_rank);
        }
        hit.cross_index_rrf_score = rank_by_endpoint
            .values()
            .map(|rank| 1.0 / (rrf_k as f64 + *rank as f64))
            .sum();
    }

    values.sort_by(|a, b| {
        b.cross_index_rrf_score
            .total_cmp(&a.cross_index_rrf_score)
            .then(a.endpoint_priority.cmp(&b.endpoint_priority))
            .then(a.source_rank.cmp(&b.source_rank))
            .then(stable_key(a).cmp(&stable_key(b)))
    });
    values
}

/// Select final context after fusion. First give each eligible endpoint one slot, if available;
/// then fill remaining slots by global RRF order. No fixed per-source quota is imposed.
pub fn select_source_aware(fused: &[SearchHit], final_top_k: usize) -> Vec<SearchHit> {
    if final_top_k == 0 || fused.is_empty() {
        return Vec::new();
    }

    let mut endpoints: BTreeMap<String, i32> = BTreeMap::new();
    for hit in fused {
        for source in &hit.source_references {
            endpoints
                .entry(source.endpoint_id.clone())
                .and_modify(|priority| *priority = (*priority).min(source.endpoint_priority))
                .or_insert(source.endpoint_priority);
        }
    }
    let mut ordered_endpoints: Vec<(String, i32)> = endpoints.into_iter().collect();
    ordered_endpoints.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));

    let mut selected = Vec::new();
    let mut selected_keys = BTreeSet::new();
    let mut represented = BTreeSet::new();

    // Pass 1: one best candidate from each eligible endpoint, in configured priority order.
    for (endpoint_id, _) in &ordered_endpoints {
        if selected.len() >= final_top_k {
            break;
        }
        if represented.contains(endpoint_id) {
            continue;
        }
        if let Some(hit) = fused.iter().find(|hit| {
            hit.source_references
                .iter()
                .any(|s| &s.endpoint_id == endpoint_id)
                && !selected_keys.contains(&stable_key(hit))
        }) {
            let key = stable_key(hit);
            selected_keys.insert(key);
            for source in &hit.source_references {
                represented.insert(source.endpoint_id.clone());
            }
            selected.push(hit.clone());
        }
    }

    // Pass 2: fill remaining slots using the fused ranking.
    for hit in fused {
        if selected.len() >= final_top_k {
            break;
        }
        if selected_keys.insert(stable_key(hit)) {
            for source in &hit.source_references {
                represented.insert(source.endpoint_id.clone());
            }
            selected.push(hit.clone());
        }
    }
    selected
}

/// Convenience entry point for the complete consolidation path: fuse the entire candidate
/// pool first, then apply the final context Top-K selection.
pub fn consolidate_ranked_lists(
    lists: Vec<Vec<SearchHit>>,
    rrf_k: usize,
    final_top_k: usize,
) -> Vec<SearchHit> {
    let fused = fuse_ranked_lists(lists, rrf_k);
    select_source_aware(&fused, final_top_k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn hit(endpoint: &str, index: &str, chunk: usize, rank: usize, priority: i32) -> SearchHit {
        SearchHit {
            endpoint_id: endpoint.into(),
            index_name: index.into(),
            source_id: Some(index.into()),
            document_id: Some(format!("doc-{chunk}")),
            chunk_id: format!("chunk-{chunk}"),
            content: format!("original {endpoint} content {chunk}"),
            title: Some(format!("title-{endpoint}")),
            url: Some("https://example.test/same-page".into()),
            product: None,
            release: None,
            retrieval_score: Some(0.1),
            cross_index_rrf_score: 0.0,
            reranker_score: Some(0.99),
            reranker_name: Some("endpoint-cohere".into()),
            source_rank: rank,
            endpoint_priority: priority,
            source_references: Vec::new(),
            raw: Value::Null,
        }
    }

    #[test]
    fn retains_all_candidates_then_covers_sources_before_filling() {
        let lists: Vec<Vec<SearchHit>> = (0..5)
            .map(|source| {
                let endpoint = format!("endpoint-{source}");
                (1..=20)
                    .map(|rank| hit(&endpoint, &endpoint, rank, rank, source))
                    .collect()
            })
            .collect();
        let fused = fuse_ranked_lists(lists, 60);
        assert_eq!(fused.len(), 100);
        let selected = select_source_aware(&fused, 8);
        assert_eq!(selected.len(), 8);
        for source in 0..5 {
            let endpoint = format!("endpoint-{source}");
            assert!(selected.iter().any(|h| h
                .source_references
                .iter()
                .any(|r| r.endpoint_id == endpoint)));
        }
    }

    #[test]
    fn stable_identity_merges_and_preserves_each_original_chunk_text() {
        let a = hit("endpoint-a", "shared-index", 7, 1, 0);
        let b = hit("endpoint-b", "shared-index", 7, 1, 1);
        let fused = fuse_ranked_lists(vec![vec![a], vec![b]], 60);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].source_references.len(), 2);
        assert!(fused[0]
            .source_references
            .iter()
            .any(|r| r.original_content.contains("endpoint-a")));
        assert!(fused[0]
            .source_references
            .iter()
            .any(|r| r.original_content.contains("endpoint-b")));
    }

    #[test]
    fn url_is_not_a_deduplication_key() {
        let a = hit("endpoint", "index", 1, 1, 0);
        let b = hit("endpoint", "index", 2, 2, 0);
        let fused = fuse_ranked_lists(vec![vec![a, b]], 60);
        assert_eq!(fused.len(), 2);
    }

    #[test]
    fn native_scores_are_not_used_for_cross_endpoint_ordering() {
        let mut a = hit("endpoint-a", "index-a", 1, 1, 0);
        let mut b = hit("endpoint-b", "index-b", 1, 2, 1);
        a.reranker_score = Some(0.01);
        b.reranker_score = Some(0.99);
        let fused = fuse_ranked_lists(vec![vec![a], vec![b]], 60);
        assert_eq!(fused[0].endpoint_id, "endpoint-a");
    }

    #[test]
    fn no_second_reranker_is_required_by_fusion() {
        let fused = fuse_ranked_lists(vec![vec![hit("endpoint", "index", 1, 1, 0)]], 60);
        assert_eq!(fused[0].reranker_score, Some(0.99));
        assert_eq!(fused[0].reranker_name.as_deref(), Some("endpoint-cohere"));
    }
}
