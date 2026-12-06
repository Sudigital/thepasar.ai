# 0001 — Neon Postgres and Privy auth

- **Status:** Accepted
- **Date:** 2026-12-05

## Context

Thepasar needs a durable store for the watchlist, decisions, and the
evidence behind each decision. It also needs identity: the hackathon judges
connect a Solana wallet, and the product already standardises on Privy for
wallet + email auth. The team runs Neon Postgres for the rest of its stack.

A Cargo workspace with `axum` + `tokio` was already chosen for the API. That
rules out a Cloudflare Workers runtime for the data path (no tokio, no raw
Postgres sockets), so the store is a normal Postgres client.

## Decision

- Store: **Neon Postgres** over `sqlx` (`PgPool`, runtime queries), with the
  schema created on boot.
- Auth: **Privy** access tokens. The API verifies the JWT against the app's
  JWKS, checks `iss = privy.io` and `aud = PRIVY_APP_ID`, and scopes every row
  by `sub` (the user DID).
- The web app wraps the dashboard in `PrivyProvider`; the API calls
  `getAccessToken()` and sends `Authorization: Bearer <token>`.
- `DATABASE_URL` is the **pooled** Neon URL with `sslmode=require`.

## Alternatives

- **SQLite/rusqlite** — no shared state across containers, no managed backups,
  and the store integration tests could not run against the production shape.
- **Neon Auth** — would add a second user/session system next to Privy. The
  product needs wallet-native login; a split-brain identity table is worse than
  one provider.
- **Supabase Auth / Clerk** — a different identity vendor than the rest of the
  stack, with no benefit for the hackathon.

## Consequences

- The API needs `DATABASE_URL`, `PRIVY_APP_ID`, and network access to Neon and
  Privy at boot. A missing env fails fast.
- The two store integration tests run when `DATABASE_URL` is set and skip
  honestly otherwise.
- No session table is stored; the token is the session. Revocation is Privy's
  job.
- Cloudflare deployment for the API must be Containers/Fly, not Workers. See
  ADR 0003.
