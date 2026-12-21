# Ravaa-Drive — satu image, dua varian backend via build-arg:
#   SQLite (default, untuk docker-compose.home.yml): docker build -t ravaa-drive .
#   PostgreSQL: docker build --build-arg RUST_FEATURES=postgres -t ravaa-drive:postgres .
# Varian dipilih saat BUILD (feature sqlx) — sesuaikan DATABASE_URL di
# environment dengan variannya (sqlite:…/file:… vs postgresql://…).

# ── Frontend stage ────────────────────────────────────────────────────────
FROM node:22-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
# npm versi image lebih lama dari yang membuat lockfile dan melewati
# optional-deps per-platform (TypeScript 7 butuh @typescript/typescript-*).
RUN npm install -g npm@^11 && npm ci
COPY frontend/ ./
RUN npm run build

# ── Backend stage ─────────────────────────────────────────────────────────
FROM rust:1-slim AS builder
ARG RUST_FEATURES=""
WORKDIR /app

# Toolchain C untuk crate native (libsqlite3-sys, mimalloc, ring).
RUN apt-get update && apt-get install -y \
    build-essential pkg-config \
    && rm -rf /var/lib/apt/lists/*

# Layer dependensi dulu agar cache paket tahan terhadap perubahan kode.
COPY Cargo.toml Cargo.lock ./
COPY crates/ravaa-server/Cargo.toml crates/ravaa-server/Cargo.toml
RUN mkdir -p crates/ravaa-server/src \
    && echo "fn main() {}" > crates/ravaa-server/src/main.rs \
    && (if [ -n "$RUST_FEATURES" ]; then cargo build --release -p ravaa-server --features "$RUST_FEATURES"; else cargo build --release -p ravaa-server; fi || true)

COPY crates/ravaa-server/src crates/ravaa-server/src
COPY crates/ravaa-server/migrations crates/ravaa-server/migrations
COPY crates/ravaa-server/migrations_postgres crates/ravaa-server/migrations_postgres
RUN if [ -n "$RUST_FEATURES" ]; then cargo build --release -p ravaa-server --features "$RUST_FEATURES"; else cargo build --release -p ravaa-server; fi

# ── Runtime stage ─────────────────────────────────────────────────────────
# Samakan rilis Debian dengan builder (rust:1-slim = trixie) supaya
# versi glibc binary tidak melampaui runtime.
FROM debian:trixie-slim

# curl untuk HEALTHCHECK (docker-compose.home.yml memanfaatkannya).
RUN apt-get update && apt-get install -y \
    ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/ravaa-drive /usr/local/bin/ravaa-drive
COPY --from=builder /app/crates/ravaa-server/migrations /app/migrations
COPY --from=builder /app/crates/ravaa-server/migrations_postgres /app/migrations_postgres
COPY --from=frontend /app/frontend/dist /app/frontend/dist

RUN useradd -r -s /bin/bash -u 1000 -m ravaa \
    && mkdir -p /data/uploads \
    && chown -R ravaa:ravaa /data /app

USER ravaa

# JWT_SECRET wajib diisi lewat environment/.env (min. 32 karakter) —
# sengaja TANPA default di image: mode production menolak start tanpanya.
ENV DATABASE_URL=file:./data/ravaa.db
ENV UPLOAD_DIR=/data/uploads
ENV STATIC_DIR=/app/frontend/dist
ENV PORT=2713
ENV APP_ENV=production
ENV MAX_BODY_SIZE=107374182400
ENV DB_MAX_CONNECTIONS=10

EXPOSE 2713

HEALTHCHECK --interval=30s --timeout=5s --retries=3 --start-period=20s \
    CMD curl -fsS http://127.0.0.1:2713/api/health || exit 1

ENTRYPOINT ["ravaa-drive"]
