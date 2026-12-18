# Build stage
FROM rust:1.82-slim AS builder

WORKDIR /app

# Install build dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    libsqlite3-dev \
    postgresql-client \
    && rm -rf /var/lib/apt/lists/*

# Copy workspace files
COPY Cargo.toml Cargo.lock ./
COPY crates/ravaa-server/Cargo.toml crates/ravaa-server/Cargo.toml

# Create dummy source to cache dependencies
RUN mkdir -p crates/ravaa-server/src \
    && echo "fn main() {}" > crates/ravaa-server/src/main.rs \
    && cargo build --release -p ravaa-server --features postgres 2>/dev/null || true

# Copy actual source
COPY crates/ravaa-server/src crates/ravaa-server/src
COPY crates/ravaa-server/migrations_postgres crates/ravaa-server/migrations_postgres

# Build with postgres feature
RUN cargo build --release -p ravaa-server --features postgres

# Runtime stage
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libsqlite3-0 \
    postgresql-client \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/ravaa-drive /usr/local/bin/ravaa-drive
COPY --from=builder /app/crates/ravaa-server/migrations_postgres /app/migrations_postgres

# Create non-root user
RUN useradd -r -s /bin/bash -u 1000 -m ravaa
RUN mkdir -p /data/uploads /app/static && chown -R ravaa:ravaa /data /app

USER ravaa

ENV DATABASE_URL=sqlite:./data/ravaa.db
ENV JWT_SECRET=ravaa-shared-secret-32-chars-minimum-ok!
ENV UPLOAD_DIR=/data/uploads
ENV PORT=2713
ENV APP_ENV=production
ENV MAX_BODY_SIZE=10737418240
ENV DB_MAX_CONNECTIONS=10

EXPOSE 2713

ENTRYPOINT ["ravaa-drive"]