use anyhow::{Context, Result};
use multicube_core::SearchHit;
use reqwest::Client;
use serde_json::{json, Value};
use std::env;

pub struct CohereReranker {
    client: Client,
    api_key: String,
    model: String,
}
impl CohereReranker {
    pub fn from_env() -> Result<Self> {
        let api_key = env::var("COHERE_API_KEY").context("COHERE_API_KEY is required")?;
        let model = env::var("COHERE_RERANK_MODEL").unwrap_or_else(|_| "rerank-v3.5".into());
        Ok(Self { client: Client::builder().timeout(std::time::Duration::from_secs(20)).build()?, api_key, model })
    }

    pub async fn rerank(&self, query: &str, mut hits: Vec<SearchHit>, top_k: usize) -> Result<Vec<SearchHit>> {
        if hits.is_empty() { return Ok(hits); }
        let documents: Vec<String> = hits.iter().map(|h| {
            format!("Title: {}\nProduct: {}\nRelease: {}\nContent: {}",
                h.title.as_deref().unwrap_or(""), h.product.as_deref().unwrap_or(""),
                h.release.as_deref().unwrap_or(""), h.content)
        }).collect();
        let payload = json!({
            "model": self.model,
            "query": query,
            "documents": documents,
            "top_n": top_k.min(hits.len()),
            "return_documents": false
        });
        let response: Value = self.client.post("https://api.cohere.com/v2/rerank")
            .bearer_auth(&self.api_key).json(&payload).send().await?
            .error_for_status()?.json().await?;
        let results = response.get("results").and_then(Value::as_array).context("Cohere response missing results")?;
        let mut reranked = Vec::new();
        for result in results {
            let idx = result.get("index").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
            if let Some(mut hit) = hits.get(idx).cloned() {
                hit.cohere_score = result.get("relevance_score").and_then(Value::as_f64);
                reranked.push(hit);
            }
        }
        Ok(reranked)
    }
}
