//! The desk loop: observe the token, let the policy decide, write the
//! rationale. The rationale is the only free-text step, and it may only
//! restate fields already present in `Evidence`.

use anyhow::Result;
use evidence::Evidence;
use policy::{Decision, Policy};

pub trait Rationale: Send + Sync {
    fn write(&self, evidence: &Evidence, decision: &Decision) -> String;
}

/// Deterministic rationale used when no model key is configured.
pub struct TemplateRationale;

impl Rationale for TemplateRationale {
    fn write(&self, e: &Evidence, d: &Decision) -> String {
        format!(
            "{} ({}) trades at ${:.8}. Liquidity is ${:.0} across the top pools, 24h volume ${:.0}, \
             top-10 holders {:.1}%. Policy says {:?} with ${:.0} at {:.0}% confidence. \
             Evidence hash {}.",
            e.name,
            e.symbol,
            e.price_usd,
            e.liquidity_usd,
            e.volume_24h_usd,
            e.top10_holder_pct,
            d.action,
            d.size_usd,
            d.confidence * 100.0,
            d.evidence_hash
        )
    }
}

pub struct Agent {
    pub cg: cg::Client,
    pub policy: Policy,
    pub portfolio_usd: f64,
    pub rationale: Box<dyn Rationale>,
}

pub struct Run {
    pub evidence: Evidence,
    pub decision: Decision,
    pub rationale: String,
}

impl Agent {
    pub async fn run(&self, address: &str) -> Result<Run> {
        let evidence = self.cg.evidence(address).await?;
        let decision = self.policy.decide(&evidence, self.portfolio_usd);
        let rationale = self.rationale.write(&evidence, &decision);
        Ok(Run {
            evidence,
            decision,
            rationale,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evidence::NewsItem;
    use policy::Action;

    fn evidence() -> Evidence {
        Evidence {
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
            news: vec![NewsItem {
                title: "Long Tail ships".into(),
                url: "https://example.com/long".into(),
                source: "Example".into(),
                posted_at: "2026-12-05T10:00:00Z".into(),
            }],
            fetched_at: "2026-12-05T11:00:00Z".into(),
        }
    }

    #[test]
    fn template_cites_evidence_and_hash() {
        let e = evidence();
        let d = Policy::default().decide(&e, 10_000.0);
        let text = TemplateRationale.write(&e, &d);
        assert!(text.contains("Long Tail"));
        assert!(text.contains(&e.hash()));
        assert_eq!(d.action, Action::Buy);
    }
}
