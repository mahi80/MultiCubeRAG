use anyhow::{Context, Result};
use multicube_core::{IndexConfig, QueryRequest, SearchHit};
use reqwest::Client;
use serde_json::{json, Value};
use std::env;

pub struct AzureSearch {
    client: Client,
    endpoint: String,
    api_key: Option<String>,
    api_version: String,
}
impl AzureSearch {
    pub fn new(endpoint: String, api_key: Option<String>, api_version: String, timeout_seconds: u64) -> Result<Self> {
        Ok(Self {
            client: Client::builder().timeout(std::time::Duration::from_secs(timeout_seconds)).build()?,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            api_key,
            api_version,
        })
    }

    pub fn from_catalog(settings: &multicube_core::AzureSearchSettings) -> Result<Self> {
        let endpoint = env::var(&settings.endpoint_env).context("Azure Search endpoint env var missing")?;
        let api_key = env::var(&settings.api_key_env).ok().filter(|s| !s.is_empty());
        Self::new(endpoint, api_key, settings.api_version.clone(), settings.timeout_seconds)
    }

    pub async fn search(&self, index: &IndexConfig, request: &QueryRequest, top: usize) -> Result<Vec<SearchHit>> {
        let url = format!("{}/indexes/{}/docs/search?api-version={}", self.endpoint, index.name, self.api_version);
        let mut select = vec![index.fields.id.clone(), index.fields.text.clone()];
        for f in [&index.fields.title, &index.fields.url, &index.fields.product, &index.fields.release].into_iter().flatten() {
            if !select.contains(f) { select.push(f.clone()); }
        }
        let mut body = json!({
            "search": request.query,
            "top": top.clamp(1, 100),
            "select": select.join(",")
        });
        if let (true, Some(vector_field)) = (index.vector_query, index.fields.vector.as_ref()) {
            body["vectorQueries"] = json!([{
                "kind": "text",
                "text": request.query,
                "fields": vector_field,
                "k": top.clamp(1, 100)
            }]);
        }
        if let Some(semantic) = &index.semantic_configuration {
            body["queryType"] = json!("semantic");
            body["semanticConfiguration"] = json!(semantic);
        }

        let mut filters = Vec::new();
        if let Some(release) = request.release.as_deref() {
            if let Some(field) = &index.fields.release {
                if index.release == "*" || index.release == release {
                    filters.push(format!("{} eq '{}'", field, odata_escape(release)));
                }
            }
        }
        if let Some(filter) = &index.static_filter { filters.push(format!("({filter})")); }
        if !filters.is_empty() { body["filter"] = json!(filters.join(" and ")); }

        let mut call = self.client.post(url).header("Content-Type", "application/json").json(&body);
        if let Some(key) = &self.api_key { call = call.header("api-key", key); }
        let response: Value = call.send().await?.error_for_status()?.json().await?;
        let docs = response.get("value").and_then(Value::as_array).context("Azure Search response missing value array")?;
        Ok(docs.iter().map(|doc| {
            let field = |name: &Option<String>| name.as_ref().and_then(|n| doc.get(n)).and_then(Value::as_str).map(str::to_owned);
            SearchHit {
                endpoint_id: index.name.clone(),
                index_name: index.name.clone(),
                chunk_id: doc.get(&index.fields.id).and_then(Value::as_str).unwrap_or_default().to_string(),
                content: doc.get(&index.fields.text).and_then(Value::as_str).unwrap_or_default().to_string(),
                title: field(&index.fields.title),
                url: field(&index.fields.url),
                product: field(&index.fields.product).or_else(|| Some(index.product.clone())),
                release: field(&index.fields.release).or_else(|| Some(index.release.clone())),
                azure_score: doc.get("@search.score").and_then(Value::as_f64),
                cross_index_rrf_score: 0.0,
                cohere_score: None,
                source_rank: 0,
                endpoint_priority: index.priority,
                source_references: Vec::new(),
                raw: doc.clone(),
            }
        }).collect())
    }
}
fn odata_escape(value: &str) -> String { value.replace(''', "''") }
