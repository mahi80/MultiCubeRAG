//! Axum HTTP API for MultiCubeRAG planning and query execution.
mod http;

pub use http::{build_router, AppState, ApiError};
