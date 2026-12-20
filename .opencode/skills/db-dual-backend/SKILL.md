---
name: db-dual-backend
description: Aturan mengubah skema & query pada ravaa-drive yang mendukung dua backend database (SQLite default dan PostgreSQL via feature). Use saat menambah kolom/tabel/migrasi, menulis SQL, menyentuh prisma/schema.prisma, atau saat build/test feature postgres bermasalah. Triggers pada "postgres", "sqlite", "migrasi", "skema", "kolom baru", "sqlx", "cfg feature".
---

# Dua Backend: SQLite + PostgreSQL

Repo ini menjalankan **dua backend dari satu codebase** via fitur Cargo:
`default = ["sqlite"]`, `postgres = ["sqlite", …]` (postgres selalu mengikut
sertakan sqlite — tool migrasi & backup tetap butuh keduanya).

## Peta file

| Keperluan | SQLite | PostgreSQL |
|---|---|---|
| Migrasi SQL | `crates/ravaa-server/migrations/*.sql` | `crates/ravaa-server/migrations_postgres/*.sql` |
| Query konstan | `#[cfg(all(feature="sqlite", not(feature="postgres")))]` | `#[cfg(feature="postgres")]` |
| Modul calendar | `src/calendar.rs` | `src/calendar_postgres.rs` |
| Pool type | `state.rs` → `DbPool` (cfg) | idem — **postgres menang bila dua-duanya aktif** |
| Test | `tests/*_smoke.rs` (`#![cfg(not(feature = "postgres"))]`) | `tests/pg_smoke.rs` (`#![cfg(feature = "postgres")]`, auto-skip bila PG mati) |

## Menambah kolom / tabel (checklist)

1. **`prisma/schema.prisma`** — sumber kebenaran skema (salinan skema lama).
   Tambah kolom di model yang sama, gaya Prisma (`createdAt DateTime @default(now())`).
2. **`migrations/000N_*.sql`** — idempoten (`CREATE TABLE IF NOT EXISTS`,
   `ALTER TABLE … ADD COLUMN` hanya bila aman diulang), nama kolom camelCase
   di-quote: `"createdAt"`. Ikuti komentar & urutan file yang sudah ada.
3. **`migrations_postgres/000N_*.sql`** — versi PG-nya: tipe disesuaikan
   (`TEXT`↔`VARCHAR`, `BIGINT`, `BOOLEAN`, `TIMESTAMP`/`DATETIME`, default
   `CURRENT_TIMESTAMP`). Lihat perbedaan file `0001_init.sql` kedua folder
   sebagai referensi.
4. Jalankan `cargo test` (migrasi jalan otomatis saat `db::*::connect`).
5. Kalau ada query lama yang menyentuh kolom itu → perbarui **kedua varian cfg**.

> Nama file migrasi jangan diubah setelah pernah dijalankan (sqlx menyimpan
> checksum) — selalu tambah file baru `000N_*.sql`.

## Menulis query — pola wajib

```rust
// src/<fitur>/queries.rs
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_EVENT: &str =
    "SELECT id, calendarId, title FROM \"CalendarEvent\" WHERE id = ?";

#[cfg(feature = "postgres")]
pub const SELECT_EVENT: &str =
    "SELECT \"id\", \"calendarId\", \"title\" FROM \"CalendarEvent\" WHERE id = $1";
```

Aturan:
1. **Placeholder**: `?` (SQLite) vs `$1` (PostgreSQL).
2. **Kolom camelCase di-quote** (`"createdAt"`) — wajib di PG; di PG unquoted
   jadi huruf kecil semua dan tidak match.
3. Untuk query pendek, pola runtime juga dipakai: `if cfg!(feature = "postgres") { … } else { … }`
   (contoh: `src/plugin.rs`). Pilih satu gaya per lokasi, jangan campur buta.
4. Binding urutannya sama; tipe `bool`/`i64` aman di dua-duanya, tetapi
   **datetime** harus lewat format Prisma (`db::prisma_now()`,
   `db::parse_dt()`) supaya kompatibel dua arah.
5. `INSERT` kolom ikut diquote di varian PG.
6. Jangan pakai fitur SQLite-only (`strftime`, `json_extract`, `PRAGMA`,
   `VACUUM INTO`) di jalur PG — pisahkan lewat cfg.

## Menguji keduanya

```bash
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH

cargo test                                   # jalur SQLite (default) — wajib lulus
cargo build --features postgres              # kompilasi jalur PG harus bersih
cargo clippy --all-targets --features postgres -- -D warnings

# Integration test PG sungguhan (server wajib hidup; auto-skip bila mati):
#   docker compose -f docker-compose.postgres.yml up -d
PG_TEST_URL=postgresql://ravaa:ravaa123@localhost:5433/ravaa_test \
  cargo test --features postgres --test pg_smoke
```

`pg_smoke` **meng-DROP & membuat ulang schema** di database target — jangan
arahkan ke database produksi.

## Migrasi data lama

```bash
./target/release/ravaa-drive migrate-to-postgres
```
Subcommand di `src/migrate.rs` (SQLite → baris-per-baris ke PG). Config via
`DATABASE_URL`.

## Jebakan

- Menambah rute calendar hanya di `calendar.rs` → `--features postgres` tidak
  punya rutenya; `lib.rs` memakai dua blok cfg (`calendar::` vs
  `calendar_postgres::`) dan `docs.rs` punya dua `ApiDoc`.
- Query inline pakai `?` lalu build `--features postgres` merah.
- Mengubah `migrations/0001_init.sql` yang sudah terlanjur dijalankan →
  checksum beda / kolom dobel. Tambah file baru.
- Lupa `prisma/schema.prisma` → dokumentasi & tooling jadi tidak sinkron.
