# Thepasar

An autonomous Solana trading agent for the long tail of markets. It observes a
token through Coingecko, scores risk, decides under a deterministic policy, and
signs the decision to a devnet Anchor program. The record holds the SHA-256 of
the evidence, so anyone can recompute it from the stored bytes.

Built for the **Coingecko × Superteam Long Tail hackathon**, **AI Agents** track
(1–15 Dec 2026).

> Data by Coingecko API. The API key stays server-side; the browser never sees
> it.

## What it does

1. **Observe** — token info (mint/freeze authority, honeypot, GT score),
   top holders, pools, 24h volume, and news, all from Coingecko.
2. **Orient** — compose a typed `Evidence` document and hash it with SHA-256.
3. **Decide** — a deterministic policy owns the action and the size. Hard
   blocks: honeypot, live mint authority, live freeze authority, liquidity
   below $50k, top-10 holders above 60%. A deep drawdown exits. Otherwise it
   sizes a trade within the risk budget and the pool's liquidity.
4. **Write the rationale** — a deterministic template restates the fields in
   `Evidence`. No model is called, so a rationale cannot invent a price.
5. **Record** — the API signs `record_decision` on the `thepasar` Anchor
   program with the desk keypair, then stores the transaction signature with
   the row. The record holds the 32-byte evidence hash.
6. **Publish** — a daily brief that links each decision to its devnet
   transaction.

## Architecture

```
apps/
  api/       Rust axum binary: REST + SSE, reads Coingecko server-side
  web/       Vite + React dashboard, token report, decision log, brief
crates/
  cg/        typed Coingecko Pro client (token info, holders, pools, news)
  evidence/  Evidence document + canonical JSON + SHA-256
  policy/    deterministic risk rules and sizing
  desk/      observe -> decide loop + rationale
  store/     Neon Postgres: watchlist, decisions, evidence (user-scoped)
  chain/     devnet recorder: builds and signs record_decision
  brief/     daily Markdown brief with citations
programs/
  thepasar/  Anchor program: DeskConfig, Position, DecisionRecord
xtask/       demo helpers
```

### Deploying to Cloudflare

- **Web** → Cloudflare Pages. Build command `cd apps/web && bun install && bun run build`,
  output `apps/web/dist`. Set `VITE_API_URL` to the API origin.
- **API** → this is a long-running Rust binary (axum + tokio + Neon Postgres)
  that also signs Solana transactions. It cannot run on Cloudflare Workers
  as-is; use **Cloudflare Containers** with the included `apps/api/Dockerfile`,
  or Fly.io/Railway. A Workers rewrite would need `workers-rs`, a Postgres HTTP
  driver, and a keypair service.
- **Database** → Neon Postgres (pooled `DATABASE_URL`).
- **Auth** → Privy (`PRIVY_APP_ID` on the API, `VITE_PRIVY_APP_ID` on Pages).
- **Program** → devnet (`anchor deploy`).

## Quick start

Prerequisites: Rust 1.100+, Bun 1.4+, and the Solana CLI 4.x (its
`cargo-build-sbf` builds the program; the Anchor CLI is not needed).

```bash
cp .env.example .env          # COINGECKO_API_KEY, DATABASE_URL, PRIVY_APP_ID, SOLANA_KEYPAIR
cargo test --workspace        # unit tests; store integration tests run when DATABASE_URL is set
cargo run -p api --bin thepasar-api   # http://localhost:3100
cd apps/web && bun install && cp .env.example .env && bun run dev   # http://localhost:3101
```

Paste any Solana token address (the default is BONK) and press **Run desk**.
The API rejects an address that is not base58 of 32 bytes, limits each user to
one run every 30 seconds, signs the decision on devnet, then stores the row.

### Database (Neon)

The store is Neon Postgres over `sqlx`. Set `DATABASE_URL` to the **pooled**
connection string (`...-pooler...`). The schema is created on boot; every row
is scoped by the Privy `sub` (the user DID), so two members never share a
watchlist or a decision log. The API calls `sqlx::query` at runtime, so no
database is required to compile.

`evidence_json` is `TEXT`, not `jsonb`: the canonical bytes are what the hash is
taken over, and `jsonb` reorders keys. The ignored store tests prove the round
trip:

```bash
DATABASE_URL=... cargo test -p store -- --ignored
```

### Auth (Privy)

The web app wraps the dashboard in `PrivyProvider`
(`VITE_PRIVY_APP_ID`). Every data route on the API requires
`Authorization: Bearer <privy_access_token>`; the API verifies the JWT against
the app's JWKS (`https://auth.privy.io/api/v1/apps/{PRIVY_APP_ID}/jwks.json`),
checks `iss` = `privy.io` and `aud` = the app id, and uses `sub` as the row
owner. `/health` is public; everything else is authenticated.

### Deploy the program

Devnet activated **SIMD-0500** (SBPF v0/v1/v2 deployment disabled), so `anchor
build` fails on its bundled platform-tools v1.52. Build SBPFv3 directly and
deploy with the Solana CLI:

```bash
solana config set --url devnet
cargo build-sbf --arch v3 --manifest-path programs/thepasar/Cargo.toml \
  --sbf-out-dir target/deploy
solana program deploy target/deploy/thepasar.so \
  --program-id target/deploy/thepasar-keypair.json \
  --url "$SOLANA_RPC_URL" \
  --keypair ~/.config/solana/sudigital-dev.json
# THEPASAR_PROGRAM_ID = the pubkey of target/deploy/thepasar-keypair.json
```

The API signs with `SOLANA_KEYPAIR` (the desk authority). The key never reaches
the browser; the UI only receives the transaction signature.

Deployed devnet program: `EPtn4zYW9rHuWspbnoE3pPFeLADL1V3YNmD23nBU8DyM`.

## How Coingecko API is used

| Product surface                                     | Endpoint                                                     |
| --------------------------------------------------- | ------------------------------------------------------------ |
| Price, 24h move, liquidity, volume                  | `onchain/networks/solana/tokens/{address}/pools`             |
| Security: mint/freeze authority, honeypot, GT score | `onchain/networks/solana/tokens/{address}/info`              |
| Holder concentration                                | `.../top_holders` and `info.holders.distribution_percentage` |
| Narrative / media layer                             | `news` filtered by `related_coin_ids`                        |

The key is read from `COINGECKO_API_KEY` on the server. The browser calls this
API, never Coingecko directly. Every figure in the UI and the brief is copied
from a stored `evidence_json`; its SHA-256 is the on-chain hash.

## How Solana is used

- Every `/run` signs `record_decision` on the `thepasar` program (devnet) with
  the desk authority keypair. The signature is stored with the row and returned
  to the browser, which links it to the Solana Explorer.
- `DeskConfig` is the desk authority; `DecisionRecord` stores the 32-byte
  `evidence_hash` and `decision_hash`; `Position` is a paper trade.
- `open_position` takes the `DecisionRecord` for its nonce, requires a BUY
  action, and copies the record's evidence hash. The dashboard records
  decisions; opening paper positions is not wired to the UI.
- To verify a decision, hash the stored `evidence_json` text with SHA-256 and
  compare it with the `Evidence` column and the record account. The UI does
  this per row (**Check**). No DEX routing is used, because devnet liquidity is
  unreliable; the program is the execution surface.

## Screenshots

![Privy sign-in on the shadcn dashboard](docs/screenshots/login.png)

## Demo (3 minutes)

1. **0:00** — The long tail: 51M tokens, manual due diligence.
2. **0:20** — Paste BONK; the desk observes price, liquidity, holders,
   authorities, and news.
3. **0:50** — The evidence panel shows every field and the hash.
4. **1:20** — The policy sizes $200 at 60% confidence; reasons cite the
   liquidity and GT score.
5. **1:50** — The decision is recorded on devnet; open the transaction link.
6. **2:20** — The daily brief renders with the evidence hash and the signature.
7. **2:40** — Press **Check**; the stored bytes hash to the on-chain value.

## Full gate

Run it with one line (drop the last `&& anchor test` until the program is
deployed):

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && bun run --cwd apps/web build
```

A task branch is ready to open a pull request only when all of these hold:

- every PASAR-1 `Plan` step is ticked and `## Verify` passes;
- `bun run gate` is green (and `gate:full` once the program is deployed);
- `code-review-and-quality` returns **Approve** with no Required findings;
- auth/schema changes carry the human risk-lane review.

The gate ends by asking to open the PR; nothing is pushed before an explicit
yes.

## Verification

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/web && bun run build
DATABASE_URL=... cargo test -p store -- --ignored   # Neon round trip
```

The program has host unit tests (`cargo test -p thepasar`) that pin each
account's space against its Borsh payload. The deployable binary is built with
`bun run gate:full`.

End-to-end click path: paste `DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263`
→ report → decision → evidence hash → brief.

## What was built from 1 Dec

Everything in this repository is new work: the Coingecko client, the evidence
hash, the policy engine, the desk loop, the Anchor program and its devnet
recorder, the API, and the dashboard. No Builder Kit recipe code was copied; the recipes were read for
endpoint shapes only.

## Attribution

Data by [Coingecko API](https://www.coingecko.com/en/api). Attribution appears
in the app header, the brief, and this README, per the
[attribution guide](https://brand.coingecko.com/resources/attribution-guide).

## License

MIT.
