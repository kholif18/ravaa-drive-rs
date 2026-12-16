# syntax=docker/dockerfile:1
# ═══ Ravaa-Drive (Rust) ═══
# Multi-stage: frontend (Vite) → server (Rust) → runtime tipis.
# Build di mesin dev/CI — BUKAN di mini PC (RAM kecil).
# Hasil: 1 binary + file statis, tanpa Node.js.

# ── Stage 1: build frontend ───────────────────────────────────────────────
FROM node:24-bookworm-slim AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund || npm install --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

# ── Stage 2: build server Rust ────────────────────────────────────────────
FROM rust:1.99-bookworm AS builder
WORKDIR /build
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*
# Manifest dulu agar layer dependensi bisa di-cache Docker
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
RUN cargo build --release --locked

# ── Stage 3: runtime tipis ────────────────────────────────────────────────
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -r -u 1000 -m ravaa

WORKDIR /app
COPY --from=builder /build/target/release/ravaa-drive /usr/local/bin/ravaa-drive
COPY --from=frontend /build/frontend/dist /app/frontend/dist
RUN mkdir -p /app/data && chown -R ravaa:ravaa /app/data

# APP_ENV=production → JWT_SECRET wajib dari environment (hard-fail, seperti lama)
ENV DATABASE_URL=file:/app/data/ravaa.db \
    UPLOAD_DIR=/app/data/uploads \
    STATIC_DIR=/app/frontend/dist \
    PORT=2713 \
    APP_ENV=production \
    MIMALLOC_PURGE_DELAY=0 \
    RUST_LOG=info

# volume data (SQLite + uploads) — dimiliki user runtime (uid 1000)
VOLUME /app/data
EXPOSE 2713

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s \
    CMD curl -fsS http://127.0.0.1:2713/api/health || exit 1

USER ravaa
ENTRYPOINT ["ravaa-drive"]
