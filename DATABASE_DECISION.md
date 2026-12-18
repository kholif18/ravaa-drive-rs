# Database Selection: PostgreSQL vs MariaDB for Ravaa-Drive

**Decision Date**: 18 Dec 2026  
**Context**: Ravaa-Drive Rust currently uses SQLite (WAL mode, 4 connections). Target: multi-user support.

---

## Recommendation: **PostgreSQL** ✓

### Why PostgreSQL wins for this project

| Criterion | PostgreSQL | MariaDB/MySQL |
|-----------|------------|---------------|
| **Rust/SQLx support** | First-class, most mature | Good but fewer features |
| **Concurrency (MVCC)** | True MVCC - readers never block writers | MVCC in InnoDB but more lock contention |
| **JSON/JSONB** | Excellent (indexable, operators) | Good (JSON since 5.7) but slower |
| **Full-text search** | Built-in `tsvector`/`tsquery` | Basic (no ranking, limited) |
| **PostGIS (geo)** | Native extension | Separate engine, limited |
| **Async/Rust ecosystem** | `sqlx` native, `deadpool-postgres`, `bb8-postgres` | `sqlx` + `mysql_async`, fewer pool options |
| **Backup (online)** | `pg_dump` / `pg_basebackup` / `barman` | `mysqldump` (locks), `xtrabackup` |
| **Replication** | Streaming, logical, synchronous | Row-based, GTID, less flexible |
| **Extensions** | 1000+ (pgvector, pg_cron, pg_partman) | Limited plugin system |
| **Single-file deploy** | ❌ (needs server process) | ❌ (needs server process) |
| **Resource usage** | Higher (~50-100 MB base) | Slightly lower (~30-60 MB base) |
| **Learning curve** | Standard SQL, strict types | MySQL dialect quirks, looser types |

---

## Why PostgreSQL specifically for Ravaa-Drive

### 1. SQLx Integration (Primary Reason)
```rust
// PostgreSQL - first-class support
use sqlx::postgres::PgPoolOptions;
let pool = PgPoolOptions::new().max_connections(20).connect(&url).await?;

// MariaDB - requires mysql_async backend, fewer features
use sqlx::mysql::MySqlPoolOptions;
let pool = MySqlPoolOptions::new().max_connections(20).connect(&url).await?;
```
- `sqlx::query!` compile-time checking: PostgreSQL > MySQL
- More migrations examples, better tooling
- `deadpool-postgres` is the standard async pool

### 2. Features ravaa-drive needs
- **Full-text search** → `tsvector` for file names, content, notes
- **JSONB** → flexible metadata (tags, custom fields, share settings)
- **Advisory locks** → for distributed locking without extra tables
- **LISTEN/NOTIFY** → real-time updates (WebSocket alternative)
- **Materialized views** → precompute storage stats, recent files
- **Partial indexes** → `WHERE is_trashed = false` optimization

### 3. OxiCloud uses PostgreSQL
- Same stack: Rust + Axum
- Proven at scale (10k users target)
- Architecture docs mention PostgreSQL benefits

---

## Migration Path (SQLite → PostgreSQL)

### Phase 1: Abstraction Layer (2-3 weeks)
```rust
// src/db/backend.rs
pub trait DatabaseBackend: Send + Sync {
    fn query(&self, sql: &str) -> BoxFuture<'_, Result<Vec<Row>, Error>>;
    fn execute(&self, sql: &str) -> BoxFuture<'_, Result<u64, Error>>;
    fn transaction(&self) -> BoxFuture<'_, Result<Box<dyn Transaction>, Error>>;
}

pub struct SqliteBackend { pool: SqlitePool }
pub struct PostgresBackend { pool: PgPool }

// Cargo.toml features
[features]
default = ["sqlite"]
sqlite = ["sqlx/sqlite"]
postgres = ["sqlx/postgres"]
```

### Phase 2: Schema Migration
```sql
-- PostgreSQL types
CREATE TABLE "User" (
    id TEXT PRIMARY KEY,
    email TEXT UNIQUE NOT NULL,
    password TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'user',
    "storageLimit" BIGINT NOT NULL DEFAULT 5368709120,
    "storageUsed" BIGINT NOT NULL DEFAULT 0,
    "isActive" BOOLEAN NOT NULL DEFAULT true,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Indexes for multi-user performance
CREATE INDEX idx_file_owner ON "File"("ownerId");
CREATE INDEX idx_file_folder ON "File"("folderId");
CREATE INDEX idx_file_trashed ON "File"("isTrashed") WHERE "isTrashed" = false;
CREATE INDEX idx_share_token ON "Share"("shareToken") WHERE "shareToken" IS NOT NULL;
```

### Phase 3: Data Migration Tool
```bash
# Built-in command
ravaa-drive migrate-to-postgres \
  --sqlite-path ./data/ravaa.db \
  --postgres-url postgresql://user:pass@localhost/ravaa

# Or Docker Compose migration service
```

### Phase 4: Config & Deploy
```yaml
# docker-compose.home.yml
services:
  app:
    environment:
      DATABASE_BACKEND: postgres
      DATABASE_URL: postgresql://ravaa:secret@db:5432/ravaa
  db:
    image: postgres:16-alpine
    environment:
      POSTGRES_DB: ravaa
      POSTGRES_USER: ravaa
      POSTGRES_PASSWORD_FILE: /run/secrets/db_password
    volumes:
      - pgdata:/var/lib/postgresql/data
    secrets:
      - db_password
```

---

## MariaDB - When to Consider

Only if:
- Team already has MariaDB expertise/infrastructure
- Existing MariaDB cluster to reuse
- Very strict RAM limits (<200 MB total) - MariaDB base is ~20 MB lighter
- Need MySQL-specific features (unlikely)

---

## Verdict

**PostgreSQL** - no contest for new Rust project.

**Action items**:
1. [ ] Add `postgres` feature flag to Cargo.toml
2. [ ] Create `DatabaseBackend` trait abstraction
3. [ ] Implement `PostgresBackend` with sqlx-postgres
4. [ ] Port schema to PostgreSQL (SQLx migrations)
5. [ ] Build `migrate-to-postgres` CLI command
6. [ ] Update Docker Compose with postgres service
7. [ ] Run all 26 test suites against PostgreSQL
8. [ ] Benchmark: 10 concurrent users, mixed read/write

**Timeline**: 4-6 weeks for full migration with dual-backend support.

**Keep SQLite as default** for embedded/single-user (current strength). PostgreSQL as opt-in for multi-user deployments.
