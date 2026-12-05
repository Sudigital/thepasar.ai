//! The evidence document the agent reasons over.
//!
//! Every field is copied from a Coingecko response; the document is serialized
//! with a stable field order and hashed, so the same evidence always produces
//! the same hash. The hash is what the on-chain `DecisionRecord` stores.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub url: String,
    pub source: String,
    pub posted_at: String,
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
    pub top10_holder_pct: f64,
    pub holders: u64,
    pub mint_authority: Option<String>,
    pub freeze_authority: Option<String>,
    pub is_honeypot: bool,
    pub gt_score: f64,
    pub news: Vec<NewsItem>,
    pub fetched_at: String,
}

impl Evidence {
    /// Stable JSON: the struct field order, no map key churn.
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
            top10_holder_pct: 40.779,
            holders: 1_015_142,
            mint_authority: None,
            freeze_authority: None,
            is_honeypot: false,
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
}
