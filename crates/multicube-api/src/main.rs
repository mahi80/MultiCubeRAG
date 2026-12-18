use anyhow::{Context, Result};
use multicube_api::{build_router, AppState};
use multicube_core::ClientConfig;
use std::{env, net::SocketAddr, time::Duration};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config_path = env::var("MULTICUBERAG_CLIENT_CONFIG")
        .unwrap_or_else(|_| "config/client.example.yaml".to_string());
    let config = ClientConfig::load(&config_path).with_context(|| {
        format!("load client config at {config_path}; set MULTICUBERAG_CLIENT_CONFIG")
    })?;
    let state = AppState::new(config);

    // Re-read the client config periodically so routing/filter changes need no redeploy.
    // An invalid file is logged and ignored; the last valid config stays live.
    let reload_secs: u64 = env::var("MULTICUBERAG_CONFIG_RELOAD_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    if reload_secs > 0 {
        let reload_state = state.clone();
        let path = config_path.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(reload_secs));
            tick.tick().await;
            loop {
                tick.tick().await;
                match ClientConfig::load(&path) {
                    Ok(cfg) => reload_state.replace(cfg),
                    Err(err) => {
                        tracing::warn!(error = %err, "client config reload failed; keeping previous config")
                    }
                }
            }
        });
    }

    let address: SocketAddr = env::var("MULTICUBERAG_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8081".to_string())
        .parse()
        .context("MULTICUBERAG_BIND must be a valid socket address")?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, config_path, "MultiCubeRAG API listening");
    axum::serve(listener, build_router(state))
        .await
        .context("serve MultiCubeRAG API")?;
    Ok(())
}
