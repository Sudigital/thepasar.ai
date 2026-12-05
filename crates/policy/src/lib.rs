//! Deterministic risk policy.
//!
//! The policy owns the action and the size. The LLM only writes the rationale,
//! so a hallucinated price can never change a trade. Every reason cites the
//! evidence field it came from.

use evidence::Evidence;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Action {
    Buy,
    Watch,
    Avoid,
    Exit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub token: String,
    pub action: Action,
    pub size_usd: f64,
    pub confidence: f64,
    pub reasons: Vec<String>,
    pub evidence_hash: String,
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub min_liquidity_usd: f64,
    pub max_top10_pct: f64,
    pub risk_per_trade: f64,
    pub max_drawdown_pct: f64,
    pub liquidity_share: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            min_liquidity_usd: 50_000.0,
            max_top10_pct: 60.0,
            risk_per_trade: 0.02,
            max_drawdown_pct: 25.0,
            liquidity_share: 0.01,
        }
    }
}

impl Policy {
    pub fn decide(&self, e: &Evidence, portfolio_usd: f64) -> Decision {
        let mut reasons = Vec::new();
        let mut action = Action::Watch;
        let mut size_usd = 0.0;

        if e.is_honeypot {
            action = Action::Avoid;
            reasons.push("honeypot flag is set".to_string());
        }
        if e.mint_authority.is_some() {
            action = Action::Avoid;
            reasons.push("mint authority is still live".to_string());
        }
        if e.freeze_authority.is_some() {
            action = Action::Avoid;
            reasons.push("freeze authority is still live".to_string());
        }
        if e.liquidity_usd < self.min_liquidity_usd {
            action = Action::Avoid;
            reasons.push(format!(
                "liquidity ${:.0} is below the ${:.0} floor",
                e.liquidity_usd, self.min_liquidity_usd
            ));
        }
        if e.top10_holder_pct > self.max_top10_pct {
            action = Action::Avoid;
            reasons.push(format!(
                "top-10 holders own {:.1}% (cap {:.0}%)",
                e.top10_holder_pct, self.max_top10_pct
            ));
        }
        if e.price_change_24h_pct < -self.max_drawdown_pct {
            action = Action::Exit;
            reasons.push(format!(
                "24h drawdown {:.1}% exceeds the {:.0}% stop",
                e.price_change_24h_pct, self.max_drawdown_pct
            ));
        }

        if action == Action::Watch {
            let risk_budget = portfolio_usd * self.risk_per_trade;
            let liquidity_budget = e.liquidity_usd * self.liquidity_share;
            size_usd = risk_budget.min(liquidity_budget).max(0.0);
            if size_usd > 0.0 {
                action = Action::Buy;
                reasons.push(format!(
                    "GT score {:.0} with ${:.0} liquidity clears every block",
                    e.gt_score, e.liquidity_usd
                ));
            } else {
                reasons.push("no risk budget left for this trade".to_string());
            }
        }

        let confidence = (e.gt_score / 100.0).clamp(0.0, 1.0);
        Decision {
            token: e.token.clone(),
            action,
            size_usd,
            confidence,
            reasons,
            evidence_hash: e.hash(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evidence::{Evidence, NewsItem};

    fn safe() -> Evidence {
        Evidence {
            token: "Safe111111111111111111111111111111111111111".into(),
            symbol: "SAFE".into(),
            name: "Safe Token".into(),
            price_usd: 0.42,
            liquidity_usd: 250_000.0,
            volume_24h_usd: 90_000.0,
            price_change_24h_pct: 4.0,
            top10_holder_pct: 32.0,
            holders: 12_000,
            mint_authority: None,
            freeze_authority: None,
            is_honeypot: false,
            gt_score: 72.0,
            news: vec![NewsItem {
                title: "Safe ships".into(),
                url: "https://example.com/safe".into(),
                source: "Example".into(),
                posted_at: "2026-12-05T10:00:00Z".into(),
            }],
            fetched_at: "2026-12-05T11:00:00Z".into(),
        }
    }

    #[test]
    fn safe_token_buys_within_risk_budget() {
        let d = Policy::default().decide(&safe(), 10_000.0);
        assert_eq!(d.action, Action::Buy);
        assert!((d.size_usd - 200.0).abs() < 1e-9);
        assert_eq!(d.evidence_hash.len(), 64);
    }

    #[test]
    fn honeypot_is_avoided() {
        let mut e = safe();
        e.is_honeypot = true;
        assert_eq!(Policy::default().decide(&e, 10_000.0).action, Action::Avoid);
    }

    #[test]
    fn live_mint_authority_is_avoided() {
        let mut e = safe();
        e.mint_authority = Some("Auth111".into());
        assert_eq!(Policy::default().decide(&e, 10_000.0).action, Action::Avoid);
    }

    #[test]
    fn thin_liquidity_is_avoided() {
        let mut e = safe();
        e.liquidity_usd = 1_000.0;
        assert_eq!(Policy::default().decide(&e, 10_000.0).action, Action::Avoid);
    }

    #[test]
    fn concentrated_holders_are_avoided() {
        let mut e = safe();
        e.top10_holder_pct = 88.0;
        assert_eq!(Policy::default().decide(&e, 10_000.0).action, Action::Avoid);
    }

    #[test]
    fn deep_drawdown_exits() {
        let mut e = safe();
        e.price_change_24h_pct = -40.0;
        assert_eq!(Policy::default().decide(&e, 10_000.0).action, Action::Exit);
    }

    #[test]
    fn size_is_capped_by_liquidity_share() {
        let mut e = safe();
        e.liquidity_usd = 100_000.0; // 1% = 1_000 > 2% of 10k = 200
        let d = Policy::default().decide(&e, 10_000.0);
        assert!((d.size_usd - 200.0).abs() < 1e-9);
        let d2 = Policy::default().decide(&e, 1_000_000.0);
        assert!((d2.size_usd - 1_000.0).abs() < 1e-9);
    }
}
