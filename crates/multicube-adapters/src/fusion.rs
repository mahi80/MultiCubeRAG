use multicube_core::SearchHit;
use std::collections::HashMap;

/// Cross-index RRF. Azure already performs BM25/vector RRF inside each index response;
/// this second pass fuses the ranked lists returned by the selected indexes.
pub fn fuse_ranked_lists(lists: Vec<Vec<SearchHit>>, rrf_k: usize) -> Vec<SearchHit> {
    let mut merged: HashMap<String, SearchHit> = HashMap::new();
    for list in lists {
        for (rank, hit) in list.into_iter().enumerate() {
            let key = if let Some(url) = &hit.url { url.clone() } else { format!("{}:{}", hit.index_name, hit.chunk_id) };
            let contribution = 1.0 / (rrf_k as f64 + rank as f64 + 1.0);
            merged.entry(key).and_modify(|existing| {
                existing.cross_index_rrf_score += contribution;
                if existing.content.len() < hit.content.len() { existing.content = hit.content.clone(); }
            }).or_insert_with(|| {
                let mut item = hit;
                item.cross_index_rrf_score = contribution;
                item
            });
        }
    }
    let mut values: Vec<_> = merged.into_values().collect();
    values.sort_by(|a,b| b.cross_index_rrf_score.total_cmp(&a.cross_index_rrf_score));
    values
}
