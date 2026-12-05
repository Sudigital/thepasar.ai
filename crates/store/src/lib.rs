//! Neon Postgres persistence.
//!
//! One pooled connection string (`DATABASE_URL`, the Neon pooled URL) and a
//! schema created on boot. Rows are scoped by the Privy `user_id` (the DID),
//! so two members never share a watchlist or a decision log.

use anyhow::Result;
use desk::Run;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS watchlist (
    user_id TEXT NOT NULL,
    address TEXT NOT NULL,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, address)
);
CREATE TABLE IF NOT EXISTS decisions (
    id UUID PRIMARY KEY,
    user_id TEXT NOT NULL,
    token TEXT NOT NULL,
    action TEXT NOT NULL,
    size_usd DOUBLE PRECISION NOT NULL,
    confidence DOUBLE PRECISION NOT NULL,
    reasons JSONB NOT NULL,
    evidence_hash TEXT NOT NULL,
    evidence_json JSONB NOT NULL,
    rationale TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS decisions_user_created
    ON decisions (user_id, created_at DESC);
"#;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct StoredDecision {
    pub id: String,
    pub user_id: String,
    pub token: String,
    pub action: String,
    pub size_usd: f64,
    pub confidence: f64,
    pub reasons: Value,
    pub evidence_hash: String,
    pub evidence_json: String,
    pub rationale: String,
    pub created_at: String,
}

pub struct Store {
    pool: PgPool,
}

impl Store {
    pub async fn connect(url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new().max_connections(5).connect(url).await?;
        // Serialize schema creation: concurrent `CREATE TABLE IF NOT EXISTS`
        // races on the pg_type unique index when several API instances boot.
        let mut conn = pool.acquire().await?;
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(0x6c6f_6e67_i64)
            .execute(&mut *conn)
            .await?;
        let schema = sqlx::raw_sql(SCHEMA).execute(&mut *conn).await;
        let unlock = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(0x6c6f_6e67_i64)
            .execute(&mut *conn)
            .await;
        schema?;
        unlock?;
        drop(conn);
        Ok(Self { pool })
    }

    pub async fn add_watch(&self, user_id: &str, address: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO watchlist (user_id, address) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(user_id)
        .bind(address)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn watchlist(&self, user_id: &str) -> Result<Vec<String>> {
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT address FROM watchlist WHERE user_id = $1 ORDER BY added_at",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn save(&self, user_id: &str, run: &Run) -> Result<String> {
        let id = Uuid::new_v4();
        let reasons = serde_json::to_value(&run.decision.reasons)?;
        let evidence_json: Value = serde_json::from_str(&run.evidence.canonical_json())?;
        sqlx::query(
            "INSERT INTO decisions
             (id, user_id, token, action, size_usd, confidence, reasons, evidence_hash, evidence_json, rationale)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(id)
        .bind(user_id)
        .bind(&run.decision.token)
        .bind(format!("{:?}", run.decision.action).to_uppercase())
        .bind(run.decision.size_usd)
        .bind(run.decision.confidence)
        .bind(reasons)
        .bind(&run.decision.evidence_hash)
        .bind(evidence_json)
        .bind(&run.rationale)
        .execute(&self.pool)
        .await?;
        Ok(id.to_string())
    }

    pub async fn decisions(&self, user_id: &str, limit: usize) -> Result<Vec<StoredDecision>> {
        let rows = sqlx::query_as::<_, StoredDecision>(
            "SELECT id::text, user_id, token, action, size_usd, confidence, reasons,
                    evidence_hash, evidence_json::text AS evidence_json, rationale,
                    created_at::text AS created_at
             FROM decisions WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn decision(&self, user_id: &str, id: &str) -> Result<Option<StoredDecision>> {
        let row = sqlx::query_as::<_, StoredDecision>(
            "SELECT id::text, user_id, token, action, size_usd, confidence, reasons,
                    evidence_hash, evidence_json::text AS evidence_json, rationale,
                    created_at::text AS created_at
             FROM decisions WHERE user_id = $1 AND id = $2::uuid",
        )
        .bind(user_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evidence::Evidence;
    use policy::{Action, Decision};

    fn run() -> Run {
        Run {
            evidence: Evidence {
                token: "Token111".into(),
                symbol: "LONG".into(),
                name: "Long Tail".into(),
                price_usd: 0.00000172,
                liquidity_usd: 250_000.0,
                volume_24h_usd: 90_000.0,
                price_change_24h_pct: 4.0,
                top10_holder_pct: 32.0,
                holders: 12_000,
                mint_authority: None,
                freeze_authority: None,
                is_honeypot: false,
                gt_score: 72.0,
                news: vec![],
                fetched_at: "2026-12-05T11:00:00Z".into(),
            },
            decision: Decision {
                token: "Token111".into(),
                action: Action::Buy,
                size_usd: 200.0,
                confidence: 0.72,
                reasons: vec!["clears every block".into()],
                evidence_hash: "abc".into(),
            },
            rationale: "because the numbers say so".into(),
        }
    }

    async fn store() -> Option<Store> {
        let url = std::env::var("DATABASE_URL").ok()?;
        Some(Store::connect(&url).await.expect("connect to Neon"))
    }

    #[tokio::test]
    async fn round_trips_a_decision() {
        let Some(store) = store().await else {
            eprintln!("DATABASE_URL not set; skipping Neon integration test");
            return;
        };
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        let id = store.save(&user, &run()).await.unwrap();
        let got = store.decision(&user, &id).await.unwrap().unwrap();
        assert_eq!(got.token, "Token111");
        assert_eq!(got.action, "BUY");
        assert_eq!(got.reasons, serde_json::json!(["clears every block"]));
        assert_eq!(store.decisions(&user, 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn watchlist_is_idempotent() {
        let Some(store) = store().await else {
            eprintln!("DATABASE_URL not set; skipping Neon integration test");
            return;
        };
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        store.add_watch(&user, "Token111").await.unwrap();
        store.add_watch(&user, "Token111").await.unwrap();
        assert_eq!(store.watchlist(&user).await.unwrap(), vec!["Token111"]);
    }
}
