use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRequest {
    pub query: String,
    pub product: Option<String>,
    pub release: Option<String>,
    pub top_k: Option<usize>,
    #[serde(default)]
    pub compare_releases: bool,
    #[serde(default)]
    pub include_patches: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalPlan {
    pub plan_id: Uuid,
    pub selected_indexes: Vec<SelectedIndex>,
    pub explanation: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectedIndex {
    pub name: String,
    pub product: String,
    pub release: String,
    pub kind: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub index_name: String,
    pub chunk_id: String,
    pub content: String,
    pub title: Option<String>,
    pub url: Option<String>,
    pub product: Option<String>,
    pub release: Option<String>,
    pub azure_score: Option<f64>,
    pub cross_index_rrf_score: f64,
    pub cohere_score: Option<f64>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    pub plan: RetrievalPlan,
    pub candidates_retrieved: usize,
    pub results: Vec<SearchHit>,
    pub warnings: Vec<String>,
}
