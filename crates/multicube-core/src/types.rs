use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Caller payload: product + release drive routing; nothing is inferred from query text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRequest {
    pub query: String,
    pub product: String,
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub top_k: Option<usize>,
    #[serde(default)]
    pub language: Option<String>,
    /// Per-request include/exclude filters. They can only narrow client defaults.
    #[serde(default)]
    pub filters: Vec<RequestFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestFilter {
    pub field: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// "index" (default; `index` required) or "all".
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub index: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IndexRole {
    Primary,
    Additional,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalPlan {
    pub plan_id: Uuid,
    pub client_id: String,
    pub product: String,
    pub release: Option<String>,
    pub candidates_per_index: usize,
    pub final_top_k: usize,
    /// Primary first, then additional indexes in configured order.
    pub selected_indexes: Vec<SelectedIndex>,
    pub skipped_indexes: Vec<SkippedIndex>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectedIndex {
    pub id: String,
    pub azure_index: String,
    pub product: String,
    pub release: String,
    pub role: IndexRole,
    /// OData `$filter` to send with the Azure query (and with chunk hydration).
    pub odata_filter: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkippedIndex {
    pub id: String,
    pub reason: String,
}

/// One original endpoint contribution to a consolidated evidence item.
/// Original text and native scores are retained exactly for provenance and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceReference {
    pub endpoint_id: String,
    pub index_name: String,
    pub source_id: Option<String>,
    pub document_id: Option<String>,
    pub chunk_id: String,
    pub original_content: String,
    pub title: Option<String>,
    pub url: Option<String>,
    pub product: Option<String>,
    pub release: Option<String>,
    pub source_rank: usize,
    pub retrieval_score: Option<f64>,
    pub reranker_score: Option<f64>,
    pub reranker_name: Option<String>,
    pub endpoint_priority: i32,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    /// Stable ID of the independent RAG endpoint that returned this hit.
    #[serde(default)]
    pub endpoint_id: String,
    pub index_name: String,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub document_id: Option<String>,
    pub chunk_id: String,
    pub content: String,
    pub title: Option<String>,
    pub url: Option<String>,
    pub product: Option<String>,
    pub release: Option<String>,
    pub retrieval_score: Option<f64>,
    pub cross_index_rrf_score: f64,
    pub reranker_score: Option<f64>,
    #[serde(default)]
    pub reranker_name: Option<String>,
    /// One-based position in the endpoint's already-ranked response.
    #[serde(default)]
    pub source_rank: usize,
    /// Priority is used only for deterministic source-coverage tie-breaking.
    #[serde(default)]
    pub endpoint_priority: i32,
    /// All original endpoint contributions when identical stable evidence is merged.
    #[serde(default)]
    pub source_references: Vec<SourceReference>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    pub plan: RetrievalPlan,
    pub candidates_retrieved: usize,
    pub results: Vec<SearchHit>,
    pub warnings: Vec<String>,
}
