# 0002 — Anchor decision record, no DEX routing

- **Status:** Accepted
- **Date:** 2026-12-05

## Context

The AI Agents track requires meaningful Solana use: onchain data, a wallet, a
transaction, or a program. The product's differentiator is a grounded decision
whose evidence is verifiable after the fact. Devnet DEX liquidity is thin and
unreliable, so routing real swaps on devnet would make the demo fragile without
strengthening the claim.

## Decision

- Deploy a `thepasar` **Anchor program** to devnet.
- `record_decision` stores the 32-byte SHA-256 of the canonical evidence
  document, the action, the size, and the timestamp.
- `open_position` / `close_position` store **paper** positions; no real funds
  move, and no DEX is called.
- The UI recomputes the evidence hash from the stored `evidence_json` and shows
  it next to the on-chain record.

## Alternatives

- **Jupiter/Raydium devnet swaps** — unreliable liquidity and a different
  failure surface; the demo would depend on a third party's devnet state.
- **Off-chain-only settlement** — weakest reading of "uses Solana"; judges
  cannot verify the call on-chain.
- **Solana Actions/Blink** — a transaction surface, but it does not preserve
  the evidence hash as a first-class account.

## Consequences

- A judge can verify the decision on the explorer without trusting the API.
- Execution is simulated; the product must not claim real PnL.
- Deployment needs the Anchor CLI (`avm install 1.0.2`), and the program id
  goes in `.env` as `THEPASAR_PROGRAM_ID`.
