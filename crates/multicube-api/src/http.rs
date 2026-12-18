use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use multicube_core::{plan_query, Catalog, QueryRequest, RetrievalPlan};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub catalog: Arc<Catalog>,
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub error: String,
    pub detail: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::INTERNAL_SERVER_ERROR, Json(self)).into_response()
    }
}

#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    pub query: String,
    #[serde(default)]
    pub product: Option<String>,
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub top_k: Option<usize>,
    #[serde(default)]
    pub compare_releases: bool,
    #[serde(default)]
    pub include_patches: bool,
}

impl From<PlanRequest> for QueryRequest {
    fn from(value: PlanRequest) -> Self {
        Self {
            query: value.query,
            product: value.product,
            release: value.release,
            top_k: value.top_k,
            compare_releases: value.compare_releases,
            include_patches: value.include_patches,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlanResponse {
    pub plan: RetrievalPlan,
    pub execution: ExecutionStatus,
}

#[derive(Debug, Serialize)]
pub struct ExecutionStatus {
    pub status: &'static str,
    pub detail: &'static str,
    pub selected_source_count: usize,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/plan", post(plan))
        .route("/api/query", post(query))
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "service": "multicuberag-api"}))
}

async fn ready(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ready",
        "service": "multicuberag-api",
        "catalog_indexes": state.catalog.indexes.len()
    }))
}

async fn plan(
    State(state): State<AppState>,
    Json(request): Json<PlanRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    execute_plan(state, request)
}

async fn query(
    State(state): State<AppState>,
    Json(request): Json<PlanRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    // Retrieval execution is deliberately not represented as complete yet.
    // Provider fan-out is added in a later milestone; this endpoint reports
    // planning status honestly and never fabricates empty successful results.
    execute_plan(state, request)
}

fn execute_plan(state: AppState, request: PlanRequest) -> Result<Json<PlanResponse>, ApiError> {
    if request.query.trim().is_empty() {
        return Err(ApiError {
            error: "invalid_request".into(),
            detail: "query must contain non-whitespace text".into(),
        });
    }
    if request.top_k == Some(0) || request.top_k.unwrap_or(8) > 100 {
        return Err(ApiError {
            error: "invalid_request".into(),
            detail: "top_k must be between 1 and 100".into(),
        });
    }

    let query_request: QueryRequest = request.into();
    let plan = plan_query(&state.catalog, &query_request);
    let selected_source_count = plan.selected_indexes.len();

    Ok(Json(PlanResponse {
        plan,
        execution: ExecutionStatus {
            status: "planned_only",
            detail: "Retrieval providers are not wired yet; no document or graph sources were queried.",
            selected_source_count,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::{to_bytes, Body}, http::{Request, StatusCode}};
    use tower::ServiceExt;

    fn test_state() -> AppState {
        let yaml = r#"
defaults:
  candidates_per_index: 10
  final_top_k: 5
  cross_index_rrf_k: 60
indexes:
  - name: nx-2612
    product: NX
    release: "2612"
    kind: base
    enabled: true
    priority: 10
    aliases: ["NX", "NX CAD"]
    routing_keywords: ["modeling"]
    fields:
      id: chunk_id
      text: content
      title: title
      url: url
      product: product
      release: release
      vector: embedding
    vector_query: true
  - name: teamcenter-wildcard
    product: Teamcenter
    release: "*"
    kind: base
    enabled: true
    priority: 5
    aliases: ["TC"]
    routing_keywords: ["BOM"]
    fields:
      id: chunk_id
      text: content
    vector_query: false
"#;
        let catalog: Catalog = serde_yaml::from_str(yaml).unwrap();
        catalog.validate().unwrap();
        AppState { catalog: Arc::new(catalog) }
    }

    #[tokio::test]
    async fn health_is_live() {
        let response = build_router(test_state()).oneshot(
            Request::builder().uri("/health").body(Body::empty()).unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn plan_returns_configured_product_release() {
        let response = build_router(test_state()).oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/plan")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"query":"NX modeling workflow","product":"NX","release":"2612"}"#))
                .unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["plan"]["selected_indexes"][0]["name"], "nx-2612");
        assert_eq!(value["execution"]["status"], "planned_only");
    }

    #[tokio::test]
    async fn query_does_not_claim_retrieval_success() {
        let response = build_router(test_state()).oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/query")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"query":"Find BOM","product":"Teamcenter"}"#))
                .unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["execution"]["status"], "planned_only");
        assert_eq!(value["execution"]["selected_source_count"], 1);
    }

    #[tokio::test]
    async fn blank_query_is_rejected() {
        let response = build_router(test_state()).oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/query")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"query":"   "}"#))
                .unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
