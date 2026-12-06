use std::path::Path;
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

    // The desk signs its own record; without a keypair there is no decision log.
    let program_id = std::env::var("THEPASAR_PROGRAM_ID")?;
    let keypair = std::env::var("SOLANA_KEYPAIR")?;
    let rpc_url = std::env::var("SOLANA_RPC_URL")
        .unwrap_or_else(|_| "https://api.devnet.solana.com".to_string());
    let cluster = std::env::var("SOLANA_CLUSTER").unwrap_or_else(|_| "devnet".to_string());
    let web_origin =
        std::env::var("WEB_ORIGIN").unwrap_or_else(|_| "http://localhost:3101".to_string());

    let privy = PrivyVerifier::new(app_id, jwks_url).await?;
    let store = store::Store::connect(&database_url).await?;
    let chain = chain::Chain::connect(rpc_url, &program_id, Path::new(&keypair))?;
    let state = Arc::new(AppState::new(store, coingecko_key, privy, chain, cluster));
    let app = api::router(state, &web_origin);
    let port = std::env::var("API_PORT").unwrap_or_else(|_| "3100".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("thepasar api on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
