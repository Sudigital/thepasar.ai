//! HTTP surface. Every response is JSON. All data routes require a Privy
//! access token, and every row is scoped by the token's `sub` (the user DID).
//!
//! A `/run` is only answered after the decision is signed to the `thepasar`
//! Anchor program on devnet: the transaction signature is stored with the row
//! and returned, so the log can be checked on an explorer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::{
    extract::{FromRequestParts, Path as AxumPath, Query, State},
    http::{header::AUTHORIZATION, request::Parts, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::{delete, get, post},
    Json, Router,
};
use chrono::NaiveDate;
use desk::{Agent, TemplateRationale};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use uuid::Uuid;

/// Verifies a Privy access token against the app's JWKS.
///
/// Keys rotate: the set is refreshed on a timer, and only asymmetric
/// algorithms are accepted (no `alg` confusion from the token header).
pub struct PrivyVerifier {
    app_id: String,
    jwks_url: String,
    jwks: RwLock<JwkSet>,
    http: reqwest::Client,
}

const JWKS_REFRESH: Duration = Duration::from_secs(300);

fn allowed_algorithm(alg: Algorithm) -> bool {
    matches!(alg, Algorithm::ES256 | Algorithm::RS256)
}

async fn fetch_jwks(http: &reqwest::Client, url: &str) -> anyhow::Result<JwkSet> {
    let res = http.get(url).send().await?;
    if !res.status().is_success() {
        anyhow::bail!("jwks {url} -> {}", res.status());
    }
    Ok(res.json().await?)
}

impl PrivyVerifier {
    pub async fn new(app_id: String, jwks_url: String) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?;
        let jwks = fetch_jwks(&http, &jwks_url).await?;
        let verifier = Arc::new(Self {
            app_id,
            jwks_url,
            jwks: RwLock::new(jwks),
            http,
        });
        let worker = Arc::clone(&verifier);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(JWKS_REFRESH).await;
                match fetch_jwks(&worker.http, &worker.jwks_url).await {
                    Ok(jwks) => worker.reload(jwks),
                    Err(e) => tracing::warn!(error = %e, "privy jwks refresh failed"),
                }
            }
        });
        Ok(verifier)
    }

    fn reload(&self, jwks: JwkSet) {
        if let Ok(mut guard) = self.jwks.write() {
            *guard = jwks;
        }
    }

    #[cfg(test)]
    fn has_kid(&self, kid: &str) -> bool {
        self.jwks
            .read()
            .map(|jwks| jwks.find(kid).is_some())
            .unwrap_or(false)
    }

    pub fn verify(&self, token: &str) -> anyhow::Result<String> {
        let header = decode_header(token)?;
        if !allowed_algorithm(header.alg) {
            anyhow::bail!("unsupported token algorithm {:?}", header.alg);
        }
        let kid = header
            .kid
            .ok_or_else(|| anyhow::anyhow!("token is missing a kid"))?;
        let jwks = self
            .jwks
            .read()
            .map_err(|_| anyhow::anyhow!("jwks lock is poisoned"))?;
        let jwk = jwks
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

/// One run per user per window; each run spends Coingecko credits and a devnet
/// transaction, so an unlimited loop is not acceptable.
pub struct RunGate {
    window: Duration,
    seen: Mutex<HashMap<String, Instant>>,
}

impl RunGate {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            seen: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, user: &str) -> bool {
        self.allow_at(user, Instant::now())
    }

    fn allow_at(&self, user: &str, now: Instant) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, last| now.duration_since(*last) < self.window);
        if seen.contains_key(user) {
            return false;
        }
        seen.insert(user.to_string(), now);
        true
    }

    /// Give the slot back when the run never reached devnet (Coingecko error).
    fn release(&self, user: &str) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.remove(user);
    }
}

pub struct AppState {
    pub store: store::Store,
    pub agent: Agent,
    pub privy: Arc<PrivyVerifier>,
    pub chain: chain::Chain,
    pub gate: RunGate,
    pub explorer_cluster: String,
}

impl AppState {
    pub fn new(
        store: store::Store,
        coingecko_key: impl Into<String>,
        privy: Arc<PrivyVerifier>,
        chain: chain::Chain,
        explorer_cluster: impl Into<String>,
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
            chain,
            gate: RunGate::new(Duration::from_secs(30)),
            explorer_cluster: explorer_cluster.into(),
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

/// Split a comma-separated origin list; entries that are not header values are
/// dropped rather than widening the policy.
fn origin_list(origins: &str) -> Vec<HeaderValue> {
    origins
        .split(',')
        .filter_map(|origin| {
            let origin = origin.trim();
            if origin.is_empty() {
                None
            } else {
                HeaderValue::from_str(origin).ok()
            }
        })
        .collect()
}

fn cors_layer(origins: &str) -> CorsLayer {
    let list = origin_list(origins);
    let layer = CorsLayer::new().allow_methods(Any).allow_headers(Any);
    if list.is_empty() {
        layer
    } else {
        layer.allow_origin(AllowOrigin::list(list))
    }
}

pub fn explorer_url(cluster: &str, signature: &str) -> String {
    format!("https://explorer.solana.com/tx/{signature}?cluster={cluster}")
}

/// A request may not ask for more than the UI ever shows.
fn clamp_limit(limit: usize) -> usize {
    limit.clamp(1, 100)
}

fn parse_date(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

fn parse_decision_id(id: &str) -> Option<Uuid> {
    Uuid::parse_str(id).ok()
}

pub fn router(state: Arc<AppState>, web_origin: &str) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/watchlist", get(list_watch).post(add_watch))
        .route("/watchlist/{address}", delete(remove_watch))
        .route("/run", post(run))
        .route("/decisions", get(list_decisions))
        .route("/decisions/{id}", get(get_decision))
        .route("/brief/{date}", get(get_brief))
        .layer(cors_layer(web_origin))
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

    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error: anyhow::anyhow!(message.into()),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error: anyhow::anyhow!(message.into()),
        }
    }

    fn too_many(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            error: anyhow::anyhow!(message.into()),
        }
    }

    fn bad_gateway(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            error: anyhow::anyhow!(message.into()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        if self.status.is_server_error() {
            tracing::error!(error = %self.error, "api error");
        }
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
    cg::validate_token_address(&req.address).map_err(|e| ApiError::bad_request(e.to_string()))?;
    s.store.add_watch(&user.user_id, &req.address).await?;
    let watchlist = s.store.watchlist(&user.user_id).await?;
    Ok(Json(json!({ "watchlist": watchlist })))
}

async fn remove_watch(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    AxumPath(address): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    s.store.unwatch(&user.user_id, &address).await?;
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
    cg::validate_token_address(&req.address).map_err(|e| ApiError::bad_request(e.to_string()))?;
    if !s.gate.allow(&user.user_id) {
        return Err(ApiError::too_many("one desk run every 30 seconds"));
    }

    let run = match s.agent.run(&req.address).await {
        Ok(run) => run,
        Err(e) => {
            s.gate.release(&user.user_id);
            tracing::warn!(error = %e, address = %req.address, "coingecko did not answer");
            return Err(ApiError::bad_gateway(
                "coingecko did not return evidence for this token",
            ));
        }
    };

    // Record first: a decision that is not on-chain is not a decision record.
    let nonce = chain::nonce_now();
    let tx_signature = s.chain.record(&run.decision, nonce).await.map_err(|e| {
        tracing::error!(error = %e, address = %req.address, "on-chain record failed");
        ApiError::bad_gateway("could not record the decision on devnet")
    })?;
    let id = s.store.save(&user.user_id, &run, &tx_signature).await?;

    Ok(Json(json!({
        "id": id,
        "evidence": run.evidence,
        "evidence_json": run.evidence.canonical_json(),
        "decision": run.decision,
        "rationale": run.rationale,
        "tx_signature": tx_signature,
        "explorer_url": explorer_url(&s.explorer_cluster, &tx_signature),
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
    let decisions = s
        .store
        .decisions(&user.user_id, clamp_limit(q.limit))
        .await?;
    Ok(Json(json!({ "decisions": decisions })))
}

async fn get_decision(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_decision_id(&id).ok_or_else(|| ApiError::not_found("decision not found"))?;
    match s.store.decision(&user.user_id, &id.to_string()).await? {
        Some(decision) => Ok(Json(json!(decision))),
        None => Err(ApiError::not_found("decision not found")),
    }
}

async fn get_brief(
    State(s): State<Arc<AppState>>,
    user: AuthUser,
    AxumPath(date): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let parsed =
        parse_date(&date).ok_or_else(|| ApiError::bad_request("date must be YYYY-MM-DD"))?;
    let date = parsed.format("%Y-%m-%d").to_string();
    let decisions = s.store.decisions(&user.user_id, 100).await?;
    Ok(Json(
        json!({ "date": date, "markdown": brief::render(&decisions, &date) }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::jwk::JwkSet;

    fn jwks(kid: &str) -> JwkSet {
        serde_json::from_value(json!({
            "keys": [{
                "kty": "EC",
                "crv": "P-256",
                "kid": kid,
                "x": "f83OJ3D2xF1Bg8vub9tLe1gHMzV76e8Tus9uPHvRVEU",
                "y": "x_FEzRu9m36HLN_tue659LNpXW6pCyStikYjKIWI5a0"
            }]
        }))
        .unwrap()
    }

    fn verifier() -> PrivyVerifier {
        PrivyVerifier {
            app_id: "app_test".into(),
            jwks_url: "http://127.0.0.1/unused".into(),
            jwks: RwLock::new(jwks("old")),
            http: reqwest::Client::new(),
        }
    }

    #[test]
    fn only_asymmetric_algorithms_are_accepted() {
        assert!(allowed_algorithm(Algorithm::ES256));
        assert!(allowed_algorithm(Algorithm::RS256));
        assert!(!allowed_algorithm(Algorithm::HS256));
    }

    #[test]
    fn an_hs256_token_is_rejected_before_any_key_lookup() {
        let token = "eyJhbGciOiJIUzI1NiIsImtpZCI6ImsifQ.e30.c2ln";
        let err = verifier().verify(token).unwrap_err().to_string();
        assert!(err.contains("unsupported token algorithm"), "{err}");
    }

    #[test]
    fn key_rotation_is_visible_without_a_restart() {
        let v = verifier();
        assert!(v.has_kid("old"));
        assert!(!v.has_kid("new"));
        v.reload(jwks("new"));
        assert!(v.has_kid("new"));
        assert!(!v.has_kid("old"));
    }

    #[test]
    fn cors_origins_are_an_allowlist() {
        let list = origin_list("http://localhost:3101, https://app.example, bad\norigin");
        assert_eq!(list.len(), 2);
        assert!(origin_list("").is_empty());
    }

    #[test]
    fn limits_are_clamped_to_the_ui_range() {
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(20), 20);
        assert_eq!(clamp_limit(5_000), 100);
        assert_eq!(clamp_limit(usize::MAX), 100);
    }

    #[test]
    fn dates_are_strict_yyyy_mm_dd() {
        assert!(parse_date("2026-12-05").is_some());
        assert!(parse_date("2026-12-05T00:00:00Z").is_none());
        assert!(parse_date("05-12-2026").is_none());
        assert!(parse_date("../../etc/passwd").is_none());
    }

    #[test]
    fn decision_ids_must_be_uuids() {
        assert!(parse_decision_id("3f0d7c2e-9a3b-4a1c-8e6f-1f2a3b4c5d6e").is_some());
        assert!(parse_decision_id("not-a-uuid").is_none());
        assert!(parse_decision_id("1 OR 1=1").is_none());
    }

    #[test]
    fn the_gate_allows_one_run_per_window_per_user() {
        let gate = RunGate::new(Duration::from_secs(30));
        let t = Instant::now();
        assert!(gate.allow_at("did:privy:a", t));
        assert!(!gate.allow_at("did:privy:a", t + Duration::from_secs(1)));
        assert!(gate.allow_at("did:privy:b", t + Duration::from_secs(1)));
        assert!(gate.allow_at("did:privy:a", t + Duration::from_secs(31)));
    }

    #[test]
    fn a_released_run_can_be_retried() {
        let gate = RunGate::new(Duration::from_secs(30));
        let t = Instant::now();
        assert!(gate.allow_at("did:privy:a", t));
        gate.release("did:privy:a");
        assert!(gate.allow_at("did:privy:a", t));
    }

    #[test]
    fn explorer_links_name_the_cluster_and_the_transaction() {
        assert_eq!(
            explorer_url("devnet", "5sig"),
            "https://explorer.solana.com/tx/5sig?cluster=devnet"
        );
    }
}
