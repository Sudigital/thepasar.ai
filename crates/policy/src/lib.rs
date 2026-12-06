//! Deterministic risk policy.
//!
//! The policy owns the action and the size. No model is called: the rationale
//! is a template over the same evidence, so a generated sentence can never
//! change a trade. Every reason cites the evidence field it came from.
//!
//! The policy fails closed. A block (honeypot, live or unknown authority,
//! thin liquidity, unknown or concentrated holders, missing GT score) wins over
//! every other signal, so no branch can turn missing security data into a buy.

use evidence::{Authority, Evidence};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Action {
    Buy,
    Watch,
    Avoid,
    Exit,
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Action::Buy => "BUY",
            Action::Watch => "WATCH",
            Action::Avoid => "AVOID",
            Action::Exit => "EXIT",
        })
    }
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
        let mut blocked = false;

        fn block(blocked: &mut bool, reasons: &mut Vec<String>, reason: String) {
            *blocked = true;
            reasons.push(reason);
        }

        match e.is_honeypot {
            Some(true) => block(&mut blocked, &mut reasons, "honeypot flag is set".into()),
            None => block(
                &mut blocked,
                &mut reasons,
                "honeypot risk is unknown".into(),
            ),
            Some(false) => {}
        }
        match &e.mint_authority {
            Authority::Live(address) => block(
                &mut blocked,
                &mut reasons,
                format!("mint authority {address} is still live"),
            ),
            Authority::Unknown => block(
                &mut blocked,
                &mut reasons,
                "mint authority is unknown".into(),
            ),
            Authority::Revoked => {}
        }
        match &e.freeze_authority {
            Authority::Live(address) => block(
                &mut blocked,
                &mut reasons,
                format!("freeze authority {address} is still live"),
            ),
            Authority::Unknown => block(
                &mut blocked,
                &mut reasons,
                "freeze authority is unknown".into(),
            ),
            Authority::Revoked => {}
        }
        if e.liquidity_usd < self.min_liquidity_usd {
            block(
                &mut blocked,
                &mut reasons,
                format!(
                    "liquidity ${:.0} is below the ${:.0} floor",
                    e.liquidity_usd, self.min_liquidity_usd
                ),
            );
        }
        match e.top10_holder_pct {
            Some(pct) if pct > self.max_top10_pct => block(
                &mut blocked,
                &mut reasons,
                format!(
                    "top-10 holders own {:.1}% (cap {:.0}%)",
                    pct, self.max_top10_pct
                ),
            ),
            None => block(
                &mut blocked,
                &mut reasons,
                "holder concentration is unknown".into(),
            ),
            Some(_) => {}
        }
        if e.gt_score <= 0.0 {
            block(&mut blocked, &mut reasons, "GT score is unavailable".into());
        }

        if blocked {
            return self.decision(e, Action::Avoid, 0.0, reasons);
        }
        if e.price_change_24h_pct < -self.max_drawdown_pct {
            reasons.push(format!(
                "24h drawdown {:.1}% exceeds the {:.0}% stop",
                e.price_change_24h_pct, self.max_drawdown_pct
            ));
            return self.decision(e, Action::Exit, 0.0, reasons);
        }

        let risk_budget = portfolio_usd * self.risk_per_trade;
        let liquidity_budget = e.liquidity_usd * self.liquidity_share;
        let size_usd = risk_budget.min(liquidity_budget);
        if size_usd > 0.0 {
            reasons.push(format!(
                "GT score {:.0} with ${:.0} liquidity clears every block",
                e.gt_score, e.liquidity_usd
            ));
            self.decision(e, Action::Buy, size_usd, reasons)
        } else {
            reasons.push("no risk budget left for this trade".into());
            self.decision(e, Action::Watch, 0.0, reasons)
        }
    }

    fn decision(
        &self,
        e: &Evidence,
        action: Action,
        size_usd: f64,
        reasons: Vec<String>,
    ) -> Decision {
        Decision {
            token: e.token.clone(),
            action,
            size_usd,
            confidence: (e.gt_score / 100.0).clamp(0.0, 1.0),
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
            top10_holder_pct: Some(32.0),
            holders: Some(12_000),
            mint_authority: Authority::Revoked,
            freeze_authority: Authority::Revoked,
            is_honeypot: Some(false),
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

    fn decide(e: &Evidence) -> Decision {
        Policy::default().decide(e, 10_000.0)
    }

    #[test]
    fn safe_token_buys_within_risk_budget() {
        let d = decide(&safe());
        assert_eq!(d.action, Action::Buy);
        assert!((d.size_usd - 200.0).abs() < 1e-9);
        assert!((d.confidence - 0.72).abs() < 1e-9);
        assert_eq!(d.evidence_hash.len(), 64);
        assert!(d.reasons.iter().any(|r| r.contains("clear")));
    }

    #[test]
    fn honeypot_is_avoided() {
        let mut e = safe();
        e.is_honeypot = Some(true);
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn unknown_honeypot_is_avoided() {
        let mut e = safe();
        e.is_honeypot = None;
        let d = decide(&e);
        assert_eq!(d.action, Action::Avoid);
        assert_eq!(d.size_usd, 0.0);
        assert!(d.reasons.iter().any(|r| r == "honeypot risk is unknown"));
    }

    #[test]
    fn live_mint_authority_is_avoided() {
        let mut e = safe();
        e.mint_authority = Authority::Live("Auth111".into());
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn unknown_mint_authority_is_avoided() {
        let mut e = safe();
        e.mint_authority = Authority::Unknown;
        let d = decide(&e);
        assert_eq!(d.action, Action::Avoid);
        assert!(d.reasons.iter().any(|r| r == "mint authority is unknown"));
    }

    #[test]
    fn unknown_freeze_authority_is_avoided() {
        let mut e = safe();
        e.freeze_authority = Authority::Unknown;
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn thin_liquidity_is_avoided() {
        let mut e = safe();
        e.liquidity_usd = 1_000.0;
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn concentrated_holders_are_avoided() {
        let mut e = safe();
        e.top10_holder_pct = Some(88.0);
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn unknown_holder_concentration_is_avoided() {
        let mut e = safe();
        e.top10_holder_pct = None;
        let d = decide(&e);
        assert_eq!(d.action, Action::Avoid);
        assert!(d
            .reasons
            .iter()
            .any(|r| r == "holder concentration is unknown"));
    }

    #[test]
    fn missing_gt_score_is_avoided() {
        let mut e = safe();
        e.gt_score = 0.0;
        assert_eq!(decide(&e).action, Action::Avoid);
    }

    #[test]
    fn deep_drawdown_exits() {
        let mut e = safe();
        e.price_change_24h_pct = -40.0;
        assert_eq!(decide(&e).action, Action::Exit);
    }

    #[test]
    fn a_block_wins_over_a_drawdown() {
        let mut e = safe();
        e.is_honeypot = Some(true);
        e.price_change_24h_pct = -40.0;
        let d = decide(&e);
        assert_eq!(d.action, Action::Avoid);
        assert_eq!(d.size_usd, 0.0);
    }

    #[test]
    fn size_is_capped_by_liquidity_share() {
        let mut e = safe();
        e.liquidity_usd = 100_000.0; // 1% = 1_000 > 2% of 10k = 200
        let d = decide(&e);
        assert!((d.size_usd - 200.0).abs() < 1e-9);
        let d2 = Policy::default().decide(&e, 1_000_000.0);
        assert!((d2.size_usd - 1_000.0).abs() < 1e-9);
    }

    #[test]
    fn action_display_matches_the_stored_contract() {
        assert_eq!(Action::Buy.to_string(), "BUY");
        assert_eq!(Action::Watch.to_string(), "WATCH");
        assert_eq!(Action::Avoid.to_string(), "AVOID");
        assert_eq!(Action::Exit.to_string(), "EXIT");
        assert_eq!(serde_json::to_value(Action::Buy).unwrap(), "BUY");
    }
}
