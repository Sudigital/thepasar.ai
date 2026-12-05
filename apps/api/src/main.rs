use std::sync::Arc;

use api::{AppState, PrivyVerifier};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let coingecko_key = std::env::var("COINGECKO_API_KEY")?;
    let database_url = std::env::var("DATABASE_URL")?;
    let app_id = std::env::var("PRIVY_APP_ID")?;
    let jwks_url = std::env::var("PRIVY_JWKS_URL")
        .unwrap_or_else(|_| format!("https://auth.privy.io/api/v1/apps/{app_id}/jwks.json"));

    let privy = PrivyVerifier::new(app_id, jwks_url).await?;
    let store = store::Store::connect(&database_url).await?;
    let state = Arc::new(AppState::new(store, coingecko_key, privy));
    let app = api::router(state);
    let port = std::env::var("API_PORT").unwrap_or_else(|_| "3100".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("thepasar api on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
