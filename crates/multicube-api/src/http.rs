use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use multicube_core::{plan_query, ClientConfig, PlanError, QueryRequest, RetrievalPlan};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};

/// Shared, swappable client config. A reload replaces the Arc; in-flight requests keep theirs.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<Arc<ClientConfig>>>,
}

impl AppState {
    pub fn new(config: ClientConfig) -> Self {
        Self {
            config: Arc::new(RwLock::new(Arc::new(config))),
        }
    }

    pub fn current(&self) -> Arc<ClientConfig> {
        self.config.read().expect("config lock poisoned").clone()
    }

    pub fn replace(&self, config: ClientConfig) {
        *self.config.write().expect("config lock poisoned") = Arc::new(config);
    }
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    #[serde(skip)]
    pub status: StatusCode,
    pub error: &'static str,
    pub detail: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self)).into_response()
    }
}

impl From<PlanError> for ApiError {
    fn from(e: PlanError) -> Self {
        match e {
            PlanError::InvalidRequest(detail) => ApiError {
                status: StatusCode::BAD_REQUEST,
                error: "invalid_request",
                detail,
            },
            PlanError::NotConfigured(detail) => ApiError {
                status: StatusCode::NOT_FOUND,
                error: "not_configured",
                detail,
            },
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
    let config = state.current();
    Json(json!({
        "status": "ready",
        "service": "multicuberag-api",
        "client_id": config.client_id,
        "indexes": config.indexes.len(),
        "routing_rules": config.routing.len()
    }))
}

async fn plan(
    State(state): State<AppState>,
    Json(request): Json<QueryRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    execute_plan(&state, &request)
}

async fn query(
    State(state): State<AppState>,
    Json(request): Json<QueryRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    // Retrieval is not wired yet (next step: Azure Search adapter + Cohere).
    // Report planning honestly; never fabricate empty successful results.
    execute_plan(&state, &request)
}

fn execute_plan(state: &AppState, request: &QueryRequest) -> Result<Json<PlanResponse>, ApiError> {
    let config = state.current();
    let plan = plan_query(&config, request)?;
    let selected_source_count = plan.selected_indexes.len();
    Ok(Json(PlanResponse {
        plan,
        execution: ExecutionStatus {
            status: "planned_only",
            detail: "Azure Search and reranking are not wired yet; no index was queried.",
            selected_source_count,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use tower::ServiceExt;

    const YAML: &str = r#"
client_id: test
indexes:
  - id: designcenter
    azure_index: dc-index
    product: Designcenter
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
  - id: kb
    azure_index: kb-index
    product: KB
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
  - id: teamcenter
    azure_index: tc-index
    product: Teamcenter
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
routing:
  - product: Designcenter
    additional_indexes: [kb]
"#;

    fn state() -> AppState {
        AppState::new(ClientConfig::from_yaml(YAML).unwrap())
    }

    async fn post(state: AppState, uri: &str, body: &str) -> (StatusCode, Value) {
        let response = build_router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn health_is_live() {
        let response = build_router(state())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn plan_includes_client_additional_indexes() {
        let (status, body) = post(
            state(),
            "/api/plan",
            r#"{"query":"BOM procurement","product":"Designcenter","release":"2612"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["plan"]["selected_indexes"][0]["id"], "designcenter");
        assert_eq!(body["plan"]["selected_indexes"][1]["id"], "kb");
        assert_eq!(body["execution"]["status"], "planned_only");
    }

    #[tokio::test]
    async fn unknown_product_is_404() {
        let (status, body) = post(
            state(),
            "/api/query",
            r#"{"query":"x","product":"Opcenter"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "not_configured");
    }

    #[tokio::test]
    async fn blank_query_is_400() {
        let (status, _) = post(
            state(),
            "/api/query",
            r#"{"query":"   ","product":"Teamcenter"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn config_reload_changes_routing_without_restart() {
        let state = state();
        state.replace(
            ClientConfig::from_yaml(&YAML.replace(
                "additional_indexes: [kb]",
                "additional_indexes: [kb, teamcenter]",
            ))
            .unwrap(),
        );
        let (_, body) = post(
            state,
            "/api/plan",
            r#"{"query":"x","product":"Designcenter"}"#,
        )
        .await;
        assert_eq!(body["plan"]["selected_indexes"][2]["id"], "teamcenter");
    }
}
