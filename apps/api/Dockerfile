# Thepasar API — long-running Rust binary (axum + tokio + Neon Postgres) that
# also signs devnet transactions. Deploy as a Cloudflare Container, Fly.io, or
# Railway app. Workers cannot run this image; Workers need `workers-rs`, a
# Postgres HTTP driver, and a keypair service.
FROM rust:1.100-slim AS builder
WORKDIR /app
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/api ./apps/api
COPY programs ./programs
COPY xtask ./xtask
RUN cargo build --release -p api --bin thepasar-api

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /data
COPY --from=builder /app/target/release/thepasar-api /usr/local/bin/thepasar-api
ENV API_PORT=3100
EXPOSE 3100
CMD ["thepasar-api"]
