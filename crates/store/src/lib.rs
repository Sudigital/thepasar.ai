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
    evidence_json TEXT NOT NULL,
    rationale TEXT NOT NULL,
    tx_signature TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS decisions_user_created
    ON decisions (user_id, created_at DESC);

-- Existing installs: the canonical document is bytes, not jsonb (jsonb
-- reorders keys, so a stored row would never hash back to evidence_hash).
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_schema = current_schema()
          AND table_name = 'decisions'
          AND column_name = 'evidence_json'
          AND data_type = 'jsonb'
    ) THEN
        ALTER TABLE decisions ALTER COLUMN evidence_json TYPE TEXT;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_schema = current_schema()
          AND table_name = 'decisions'
          AND column_name = 'tx_signature'
    ) THEN
        ALTER TABLE decisions ADD COLUMN tx_signature TEXT;
    END IF;
END
$$;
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
    pub tx_signature: Option<String>,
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

    /// Persist a decision with the exact canonical evidence bytes and the
    /// devnet transaction that recorded it. The stored text hashes back to
    /// `evidence_hash`; a verifier hashes these bytes, never a re-encoding.
    pub async fn unwatch(&self, user_id: &str, address: &str) -> Result<()> {
        sqlx::query("DELETE FROM watchlist WHERE user_id = $1 AND address = $2")
            .bind(user_id)
            .bind(address)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn save(&self, user_id: &str, run: &Run, tx_signature: &str) -> Result<String> {
        let id = Uuid::new_v4();
        let reasons = serde_json::to_value(&run.decision.reasons)?;
        let evidence_json = run.evidence.canonical_json();
        sqlx::query(
            "INSERT INTO decisions
             (id, user_id, token, action, size_usd, confidence, reasons, evidence_hash, evidence_json, rationale, tx_signature)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(id)
        .bind(user_id)
        .bind(&run.decision.token)
        .bind(run.decision.action.to_string())
        .bind(run.decision.size_usd)
        .bind(run.decision.confidence)
        .bind(reasons)
        .bind(&run.decision.evidence_hash)
        .bind(evidence_json)
        .bind(&run.rationale)
        .bind(tx_signature)
        .execute(&self.pool)
        .await?;
        Ok(id.to_string())
    }

    pub async fn decisions(&self, user_id: &str, limit: usize) -> Result<Vec<StoredDecision>> {
        let rows = sqlx::query_as::<_, StoredDecision>(
            "SELECT id::text, user_id, token, action, size_usd, confidence, reasons,
                    evidence_hash, evidence_json, rationale, tx_signature,
                    created_at::text AS created_at
             FROM decisions WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Decisions created on one calendar day (UTC), newest first. The bounds
    /// are pinned to UTC so the day does not depend on the session timezone,
    /// and the column stays bare so the (user_id, created_at) index is usable.
    pub async fn decisions_on(
        &self,
        user_id: &str,
        date: &str,
        limit: usize,
    ) -> Result<Vec<StoredDecision>> {
        let rows = sqlx::query_as::<_, StoredDecision>(
            "SELECT id::text, user_id, token, action, size_usd, confidence, reasons,
                    evidence_hash, evidence_json, rationale, tx_signature,
                    created_at::text AS created_at
             FROM decisions
             WHERE user_id = $1
               AND created_at >= ($2::date AT TIME ZONE 'UTC')
               AND created_at < ($2::date AT TIME ZONE 'UTC') + interval '1 day'
             ORDER BY created_at DESC LIMIT $3",
        )
        .bind(user_id)
        .bind(date)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn decision(&self, user_id: &str, id: &str) -> Result<Option<StoredDecision>> {
        let row = sqlx::query_as::<_, StoredDecision>(
            "SELECT id::text, user_id, token, action, size_usd, confidence, reasons,
                    evidence_hash, evidence_json, rationale, tx_signature,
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
    use evidence::{Authority, Evidence};
    use policy::{Action, Decision};
    use sha2::{Digest, Sha256};

    fn run() -> Run {
        let evidence = Evidence {
            token: "Token111".into(),
            symbol: "LONG".into(),
            name: "Long Tail".into(),
            price_usd: 0.00000172,
            liquidity_usd: 250_000.0,
            volume_24h_usd: 90_000.0,
            price_change_24h_pct: 4.0,
            top10_holder_pct: Some(32.0),
            holders: Some(12_000),
            mint_authority: Authority::Revoked,
            freeze_authority: Authority::Revoked,
            is_honeypot: Some(false),
            gt_score: 72.0,
            news: vec![],
            fetched_at: "2026-12-05T11:00:00Z".into(),
        };
        let decision = Decision {
            token: "Token111".into(),
            action: Action::Buy,
            size_usd: 200.0,
            confidence: 0.72,
            reasons: vec!["clears every block".into()],
            evidence_hash: evidence.hash(),
        };
        Run {
            evidence,
            decision,
            rationale: "because the numbers say so".into(),
        }
    }

    async fn store() -> Store {
        let url = std::env::var("DATABASE_URL")
            .expect("DATABASE_URL is required for the ignored store tests");
        Store::connect(&url).await.expect("connect to Neon")
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL (Neon)"]
    async fn round_trips_a_decision() {
        let store = store().await;
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        let id = store.save(&user, &run(), "5sig").await.unwrap();
        let got = store.decision(&user, &id).await.unwrap().unwrap();
        assert_eq!(got.token, "Token111");
        assert_eq!(got.action, "BUY");
        assert_eq!(got.reasons, serde_json::json!(["clears every block"]));
        assert_eq!(got.tx_signature.as_deref(), Some("5sig"));
        assert_eq!(store.decisions(&user, 10).await.unwrap().len(), 1);
    }

    /// The product claim: hash the stored bytes, get the recorded hash.
    #[tokio::test]
    #[ignore = "requires DATABASE_URL (Neon)"]
    async fn stored_evidence_hashes_back_to_the_record() {
        let store = store().await;
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        let saved = run();
        let id = store.save(&user, &saved, "5sig").await.unwrap();
        let got = store.decision(&user, &id).await.unwrap().unwrap();
        let recomputed = hex::encode(Sha256::digest(got.evidence_json.as_bytes()));
        assert_eq!(recomputed, got.evidence_hash);
        assert_eq!(recomputed, saved.evidence.hash());
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL (Neon)"]
    async fn decisions_on_returns_only_that_day() {
        let store = store().await;
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        store.save(&user, &run(), "5sig").await.unwrap();
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        assert_eq!(
            store.decisions_on(&user, &today, 100).await.unwrap().len(),
            1
        );
        assert!(store
            .decisions_on(&user, "2000-01-01", 100)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL (Neon)"]
    async fn watchlist_is_idempotent_and_removable() {
        let store = store().await;
        let user = format!("did:privy:test-{}", Uuid::new_v4());
        store.add_watch(&user, "Token111").await.unwrap();
        store.add_watch(&user, "Token111").await.unwrap();
        assert_eq!(store.watchlist(&user).await.unwrap(), vec!["Token111"]);
        store.unwatch(&user, "Token111").await.unwrap();
        assert!(store.watchlist(&user).await.unwrap().is_empty());
    }
}
