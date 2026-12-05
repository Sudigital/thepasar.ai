//! HTTP surface. Every response is JSON; `/events` is a keep-alive SSE
//! channel. All data routes require a Privy access token, and every row is
//! scoped by the token's `sub` (the user DID).

use std::sync::Arc;

use axum::{
    extract::{FromRequestParts, Path, Query, State},
    http::{header::AUTHORIZATION, request::Parts, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    routing::{get, post},
    Json, Router,
};
use desk::{Agent, TemplateRationale};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;

/// Verifies a Privy access token against the app's JWKS.
pub struct PrivyVerifier {
    app_id: String,
    jwks: JwkSet,
}

impl PrivyVerifier {
    pub async fn new(app_id: String, jwks_url: String) -> anyhow::Result<Self> {
        let jwks: JwkSet = reqwest::get(&jwks_url).await?.json().await?;
        Ok(Self { app_id, jwks })
    }

    pub fn verify(&self, token: &str) -> anyhow::Result<String> {
        let header = decode_header(token)?;
        let kid = header
            .kid
            .ok_or_else(|| anyhow::anyhow!("token is missing a kid"))?;
        let jwk = self
            .jwks
            .find(&kid)
            .ok_or_else(|| anyhow::anyhow!("unknown signing key"))?;
        let key = DecodingKey::from_jwk(jwk)?;
        let mut validation = Validation::new(header.alg);
        validation.set_audience(&[self.app_id.as_str()]);
        validation.set_issuer(&["privy.io"]);

        #[derive(Debug, Deserialize)]
        struct Claims {
            sub: String,
        }

        let data = decode::<Claims>(token, &key, &validation)?;
        Ok(data.claims.sub)
    }
}

pub struct AppState {
    pub store: store::Store,
    pub agent: Agent,
    pub privy: PrivyVerifier,
}

impl AppState {
    pub fn new(
        store: store::Store,
        coingecko_key: impl Into<String>,
        privy: PrivyVerifier,
    ) -> Self {
        Self {
            store,
            agent: Agent {
                cg: cg::Client::new(coingecko_key),
                policy: policy::Policy::default(),
                portfolio_usd: 10_000.0,
                rationale: Box::new(TemplateRationale),
            },
            privy,
        }
    }
}

/// Extracts the Privy user DID from the bearer token.
pub struct AuthUser {
    pub user_id: String,
}

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| ApiError::unauthorized("missing authorization header"))?;
        let token = header
            .strip_prefix("Bearer ")
            .ok_or_else(|| ApiError::unauthorized("expected a Bearer token"))?;
        let user_id = state
            .privy
            .verify(token)
            .map_err(|_| ApiError::unauthorized("invalid access token"))?;
        Ok(Self { user_id })
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/watchlist", get(list_watch).post(add_watch))
        .route("/run", post(run))
        .route("/decisions", get(list_decisions))
        .route("/decisions/{id}", get(get_decision))
        .route("/brief/{date}", get(get_brief))
        .route("/events", get(events))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    error: anyhow::Error,
}

impl ApiError {
    fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: anyhow::anyhow!(message.into()),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error: anyhow::anyhow!(message.into()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        (
            self.status,
            Json(json!({ "error": self.error.to_string() })),
        )
            .into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(value: anyhow::Error) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: value,
        }
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "thepasar" }))
}

async fn list_watch(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    let watchlist = s.store.watchlist(&user.user_id).await?;
    Ok(Json(json!({ "watchlist": watchlist })))
}

#[derive(Debug, Deserialize)]
struct WatchRequest {
    address: String,
}

async fn add_watch(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    Json(req): Json<WatchRequest>,
) -> Result<Json<Value>, ApiError> {
    s.store.add_watch(&user.user_id, &req.address).await?;
    let watchlist = s.store.watchlist(&user.user_id).await?;
    Ok(Json(json!({ "watchlist": watchlist })))
}

#[derive(Debug, Deserialize)]
struct RunRequest {
    address: String,
}

async fn run(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    Json(req): Json<RunRequest>,
) -> Result<Json<Value>, ApiError> {
    let run = s.agent.run(&req.address).await?;
    let id = s.store.save(&user.user_id, &run).await?;
    Ok(Json(json!({
        "id": id,
        "evidence": run.evidence,
        "decision": run.decision,
        "rationale": run.rationale,
    })))
}

#[derive(Debug, Deserialize)]
struct LimitQuery {
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

async fn list_decisions(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    Query(q): Query<LimitQuery>,
) -> Result<Json<Value>, ApiError> {
    let decisions = s.store.decisions(&user.user_id, q.limit).await?;
    Ok(Json(json!({ "decisions": decisions })))
}

async fn get_decision(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    match s.store.decision(&user.user_id, &id).await? {
        Some(decision) => Ok(Json(json!(decision))),
        None => Err(ApiError::not_found("decision not found")),
    }
}

async fn get_brief(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    Path(date): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let decisions = s.store.decisions(&user.user_id, 100).await?;
    Ok(Json(
        json!({ "date": date, "markdown": brief::render(&decisions, &date) }),
    ))
}

async fn events() -> Sse<impl futures::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let stream =
        futures::stream::once(async { Ok(Event::default().event("ready").data("connected")) });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
