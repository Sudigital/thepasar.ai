# 0004 — The API signs the decision record

- **Status:** Accepted
- **Date:** 2026-12-06

## Context

ADR 0002 deployed the `thepasar` program and left the record to the client.
Nothing signed `record_decision`, so a decision existed only in Postgres and
the UI's "on-chain record" was a claim nobody could check. The demo has no
wallet connection to the agent's authority, and a browser signature would tie
the log to whichever member happened to run the desk.

## Decision

- The API holds the desk authority keypair (`SOLANA_KEYPAIR`, server-only) and
  signs `record_decision` before it writes the row. A decision that is not
  recorded is not saved.
- The instruction is built by hand in `crates/chain` (Anchor discriminator plus
  Borsh arguments), because `anchor build` cannot produce an IDL on this
  toolchain (SBPFv3 only). Its bytes are pinned by unit tests.
- `size_usd` is whole US dollars on-chain; the database keeps the exact float.
- The canonical evidence JSON is stored as **TEXT**, never `jsonb`: `jsonb`
  reorders keys and rewrites numbers, so a stored row could never hash back to
  `evidence_hash`. The UI hashes the stored bytes and compares.
- `open_position` takes the `DecisionRecord` PDA for its nonce, requires a BUY
  action, and copies the record's evidence hash, so a paper position cannot
  cite evidence that was never recorded.

## Alternatives

- **Browser wallet signature** — asks every visitor to sign with the desk key;
  the key would live in the client, which contradicts the server-only key rule.
- **Anchor client + IDL** — needs `anchor build`, which this toolchain cannot
  run; the hand-built instruction is four accounts and 89 bytes.
- **Keep `jsonb` and hash at read time** — the hash would be over bytes the
  verifier did not see, so the record could not be checked independently.

## Consequences

- The API cannot answer `/run` without a funded devnet authority; a failure is
  a 502 and no row is written.
- Rotating the desk keypair changes the desk PDA; old records stay under the
  old desk and remain readable.
- A verifier recomputes SHA-256 over the stored `evidence_json` text and
  compares it with the `Evidence` column and the record account.
