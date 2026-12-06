//! The shareable artifact: a daily brief where every figure comes from a
//! stored decision. Coingecko attribution is mandatory on every render.
//!
//! The brief is for one date: rows from other days are excluded, so the
//! heading can never claim a day the table does not show.

use store::StoredDecision;

pub fn render(decisions: &[StoredDecision], date: &str) -> String {
    let todays: Vec<&StoredDecision> = decisions
        .iter()
        .filter(|d| d.created_at.get(..10) == Some(date))
        .collect();

    let mut out = String::new();
    out.push_str(&format!("# Thepasar — {date}\n\n"));
    out.push_str("_Data by Coingecko API_\n\n");
    if todays.is_empty() {
        out.push_str("No decisions recorded for this date. Run the desk on a token to start.\n");
        return out;
    }
    out.push_str("| Action | Token | Size | Confidence | Evidence | Tx |\n");
    out.push_str("| --- | --- | ---: | ---: | --- | --- |\n");
    for d in &todays {
        out.push_str(&format!(
            "| {} | `{}` | ${:.2} | {:.0}% | `{}` | `{}` |\n",
            d.action,
            d.token,
            d.size_usd,
            d.confidence * 100.0,
            d.evidence_hash,
            d.tx_signature.as_deref().unwrap_or("—")
        ));
    }
    if todays.iter().any(|d| d.tx_signature.is_none()) {
        out.push_str(
            "\nRows without a Tx predate the on-chain recorder; their bytes were \
             rewritten by jsonb and cannot be replayed.\n",
        );
    }
    out.push_str("\n## Why\n\n");
    for d in &todays {
        out.push_str(&format!("### {}\n\n", d.token));
        out.push_str(&format!("{}\n\n", d.rationale));
        for reason in d.reasons.as_array().map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(reason) = reason.as_str() {
                out.push_str(&format!("- {reason}\n"));
            }
        }
        out.push('\n');
    }
    out.push_str(
        "Every figure above comes from the stored canonical `evidence_json`; its SHA-256 is the \
         `Evidence` column and the devnet `DecisionRecord` holds the same 32 bytes.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(token: &str, created_at: &str, tx: Option<&str>) -> StoredDecision {
        StoredDecision {
            id: "id".into(),
            user_id: "did:privy:test".into(),
            token: token.into(),
            action: "BUY".into(),
            size_usd: 200.0,
            confidence: 0.72,
            reasons: serde_json::json!(["clears every block"]),
            evidence_hash: "abc".into(),
            evidence_json: "{\"a\":1}".into(),
            rationale: "Long Tail looks safe".into(),
            tx_signature: tx.map(str::to_string),
            created_at: created_at.into(),
        }
    }

    #[test]
    fn renders_only_the_requested_date() {
        let rows = [
            decision("TokenToday", "2026-12-05 11:00:00+00", Some("5sig")),
            decision("TokenYesterday", "2026-12-04 23:59:59+00", Some("4sig")),
        ];
        let text = render(&rows, "2026-12-05");
        assert!(text.contains("# Thepasar — 2026-12-05"));
        assert!(text.contains("TokenToday"));
        assert!(!text.contains("TokenYesterday"));
        assert!(text.contains("5sig"));
        assert!(!text.contains("4sig"));
    }

    #[test]
    fn empty_day_is_honest_even_when_other_days_have_rows() {
        let rows = [decision("TokenYesterday", "2026-12-04 10:00:00+00", None)];
        let text = render(&rows, "2026-12-05");
        assert!(text.contains("No decisions recorded for this date"));
        assert!(!text.contains("TokenYesterday"));
        assert!(text.contains("Data by Coingecko API"));
    }

    #[test]
    fn rows_without_a_transaction_do_not_claim_one() {
        let rows = [decision("TokenToday", "2026-12-05 11:00:00+00", None)];
        let text = render(&rows, "2026-12-05");
        assert!(text.contains("`—`"));
        assert!(text.contains("cannot be replayed"));
    }

    #[test]
    fn recorded_rows_carry_no_legacy_warning() {
        let rows = [decision(
            "TokenToday",
            "2026-12-05 11:00:00+00",
            Some("5sig"),
        )];
        let text = render(&rows, "2026-12-05");
        assert!(!text.contains("cannot be replayed"));
    }
}
