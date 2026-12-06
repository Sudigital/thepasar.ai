//! The evidence document the agent reasons over.
//!
//! Every field is copied from a Coingecko response; the document is serialized
//! with a stable field order and hashed, so the same evidence always produces
//! the same hash. The hash is what the on-chain `DecisionRecord` stores.
//!
//! Absence is explicit. A missing authority, honeypot flag, or holder
//! concentration is its own state, never a default that reads as safe: the
//! policy refuses to size a trade on data it could not verify.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub url: String,
    pub source: String,
    pub posted_at: String,
}

/// What Coingecko said about an authority address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    /// Explicitly revoked ("no", "null").
    Revoked,
    /// A live address that can still mint or freeze.
    Live(String),
    /// Not reported, unparsable, or "unknown".
    Unknown,
}

/// One grounded snapshot of a long-tail Solana token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub token: String,
    pub symbol: String,
    pub name: String,
    pub price_usd: f64,
    pub liquidity_usd: f64,
    pub volume_24h_usd: f64,
    pub price_change_24h_pct: f64,
    /// `None` when neither the distribution nor the top-holder list answered.
    pub top10_holder_pct: Option<f64>,
    /// `None` when Coingecko did not report a holder count.
    pub holders: Option<u64>,
    pub mint_authority: Authority,
    pub freeze_authority: Authority,
    /// `None` when Coingecko could not classify the token ("unknown").
    pub is_honeypot: Option<bool>,
    pub gt_score: f64,
    pub news: Vec<NewsItem>,
    pub fetched_at: String,
}

impl Evidence {
    /// Stable JSON: the struct field order, no map key churn. This exact
    /// string is stored and hashed; a verifier hashes the stored bytes, not a
    /// re-serialized object.
    pub fn canonical_json(&self) -> String {
        serde_json::to_string(self).expect("evidence is always serializable")
    }

    /// SHA-256 of the canonical JSON, hex encoded.
    pub fn hash(&self) -> String {
        hex::encode(Sha256::digest(self.canonical_json().as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Evidence {
        Evidence {
            token: "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263".into(),
            symbol: "Bonk".into(),
            name: "Bonk".into(),
            price_usd: 0.00000172,
            liquidity_usd: 170_350.0,
            volume_24h_usd: 825_492.0,
            price_change_24h_pct: 2.4,
            top10_holder_pct: Some(40.779),
            holders: Some(1_015_142),
            mint_authority: Authority::Revoked,
            freeze_authority: Authority::Revoked,
            is_honeypot: Some(false),
            gt_score: 59.5,
            news: vec![NewsItem {
                title: "Bonk rallies".into(),
                url: "https://example.com/bonk".into(),
                source: "Example".into(),
                posted_at: "2026-12-05T11:00:00Z".into(),
            }],
            fetched_at: "2026-12-05T11:17:12Z".into(),
        }
    }

    #[test]
    fn hash_is_stable() {
        let a = sample();
        let b = sample();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash().len(), 64);
    }

    #[test]
    fn hash_changes_when_a_field_changes() {
        let a = sample();
        let mut b = sample();
        b.price_usd = 0.00000173;
        assert_ne!(a.hash(), b.hash());
    }

    #[test]
    fn unknown_is_a_state_not_a_default() {
        let mut e = sample();
        e.is_honeypot = None;
        e.mint_authority = Authority::Unknown;
        e.top10_holder_pct = None;
        let json = e.canonical_json();
        assert!(json.contains("\"is_honeypot\":null"));
        assert!(json.contains("\"mint_authority\":\"unknown\""));
        assert!(json.contains("\"top10_holder_pct\":null"));
        let back: Evidence = serde_json::from_str(&json).unwrap();
        assert_eq!(back, e);
        assert_ne!(back.hash(), sample().hash());
    }

    #[test]
    fn live_authority_round_trips_its_address() {
        let mut e = sample();
        e.freeze_authority = Authority::Live("Freeze111".into());
        let json = e.canonical_json();
        assert!(json.contains("{\"live\":\"Freeze111\"}"));
        assert_eq!(serde_json::from_str::<Evidence>(&json).unwrap(), e);
    }
}
