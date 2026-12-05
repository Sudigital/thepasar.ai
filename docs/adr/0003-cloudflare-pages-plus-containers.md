# 0003 — Cloudflare Pages + Containers

- **Status:** Accepted
- **Date:** 2026-12-05

## Context

The deployment target is Cloudflare. The web app is a static Vite build. The API
is a long-running Rust binary (`axum` + `tokio` + `sqlx`) that opens Postgres
connections and keeps a pool. Cloudflare Workers run on `workerd`: no tokio, no
raw TCP Postgres client, and no long-lived process.

## Decision

- **Web** → Cloudflare Pages. Build `cd apps/web && bun install && bun run build`,
  publish `apps/web/dist`, set `VITE_API_URL` and `VITE_PRIVY_APP_ID`.
- **API** → Cloudflare **Containers** (the included `apps/api/Dockerfile`), or
  Fly.io/Railway if Containers is unavailable. The binary listens on `API_PORT`
  and reads `DATABASE_URL`, `COINGECKO_API_KEY`, `PRIVY_APP_ID`.
- **Database** → Neon Postgres (pooled URL).
- **Program** → devnet via `anchor deploy`.

## Alternatives

- **Workers rewrite with `workers-rs` + D1** — a different runtime, a different
  SQL dialect, and a rewrite of the store and the policy tests. It would drop
  `sqlx` and the Postgres shape the rest of the stack uses.
- **Vercel (web) + Fly (API)** — works, but the user asked for Cloudflare.
- **All-Fly** — one target, but loses Pages' static edge and the Cloudflare
  domain setup.

## Consequences

- Two deploy targets and two env surfaces: Pages (`VITE_*`) and the API
  container (`DATABASE_URL`, `PRIVY_APP_ID`, `COINGECKO_API_KEY`).
- CORS must allow the Pages origin; `CorsLayer::permissive()` is a hackathon
  default that should be tightened for production.
- The API image needs `ca-certificates` and a writable volume if SQLite were
  ever reintroduced; with Neon, the container is stateless.
