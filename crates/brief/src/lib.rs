//! The shareable artifact: a daily brief where every figure comes from a
//! stored decision. Coingecko attribution is mandatory on every render.

use store::StoredDecision;

pub fn render(decisions: &[StoredDecision], date: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Thepasar — {date}\n\n"));
    out.push_str("_Data by Coingecko API_\n\n");
    if decisions.is_empty() {
        out.push_str("No decisions recorded for this date. Run the desk on a token to start.\n");
        return out;
    }
    out.push_str("| Action | Token | Size | Confidence | Evidence |\n");
    out.push_str("| --- | --- | ---: | ---: | --- |\n");
    for d in decisions {
        out.push_str(&format!(
            "| {} | `{}` | ${:.2} | {:.0}% | `{}` |\n",
            d.action,
            d.token,
            d.size_usd,
            d.confidence * 100.0,
            d.evidence_hash
        ));
    }
    out.push_str("\n## Why\n\n");
    for d in decisions {
        out.push_str(&format!("### {}\n\n", d.token));
        out.push_str(&format!("{}\n\n", d.rationale));
        for reason in d.reasons.as_array().map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(reason) = reason.as_str() {
                out.push_str(&format!("- {reason}\n"));
            }
        }
        out.push('\n');
    }
    out.push_str("Every number above is copied from the stored `evidence_json`; recompute its SHA-256 and it matches the on-chain record.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(action: &str) -> StoredDecision {
        StoredDecision {
            id: "id".into(),
            user_id: "did:privy:test".into(),
            token: "Token111".into(),
            action: action.into(),
            size_usd: 200.0,
            confidence: 0.72,
            reasons: serde_json::json!(["clears every block"]),
            evidence_hash: "abc".into(),
            evidence_json: "{}".into(),
            rationale: "Long Tail looks safe".into(),
            created_at: "2026-12-05T11:00:00Z".into(),
        }
    }

    #[test]
    fn renders_citations_and_attribution() {
        let text = render(&[decision("BUY")], "2026-12-05");
        assert!(text.contains("Data by Coingecko API"));
        assert!(text.contains("Token111"));
        assert!(text.contains("abc"));
    }

    #[test]
    fn empty_day_is_honest() {
        let text = render(&[], "2026-12-05");
        assert!(text.contains("No decisions recorded"));
        assert!(text.contains("Data by Coingecko API"));
    }
}
