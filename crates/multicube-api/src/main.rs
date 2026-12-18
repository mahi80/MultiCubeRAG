use anyhow::{Context, Result};
use multicube_api::{build_router, AppState};
use multicube_core::Catalog;
use std::{env, net::SocketAddr, sync::Arc};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let catalog_path = env::var("MULTICUBERAG_CATALOG_PATH")
        .unwrap_or_else(|_| "config/siemens-plm.example.yaml".to_string());
    let catalog = Catalog::load(&catalog_path)
        .with_context(|| format!("load catalog at {catalog_path}; set MULTICUBERAG_CATALOG_PATH to a valid catalog"))?;

    let state = AppState { catalog: Arc::new(catalog) };
    let app = build_router(state);

    let address: SocketAddr = env::var("MULTICUBERAG_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8081".to_string())
        .parse()
        .context("MULTICUBERAG_BIND must be a valid socket address")?;

    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, catalog_path, "MultiCubeRAG API listening");
    axum::serve(listener, app).await.context("serve MultiCubeRAG API")?;
    Ok(())
}
