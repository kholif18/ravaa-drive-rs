---
name: testing
description: Panduan menulis & menjalankan test ravaa-drive Rust — pola smoke test integration (tower oneshot), fixture DB sementara, seeding user, login helper, dan gate fitur. Use saat menulis test baru, test gagal, "tambah test", "cara test rute", "kenapa test merah".
---

# Testing

## Menjalankan

```bash
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH
cargo test                       # unit (lib) + semua integration suite
cargo test --lib                 # unit test saja
cargo test --test notes_smoke    # satu suite
cargo test nama_test             # filter per nama test
cargo test --features postgres --test pg_smoke   # jalur PG (auto-skip bila mati)
```

Hasil yang diharapkan: **0 failed**. Suite PG/Postgres di-gate `#![cfg(feature = "postgres")]`,
suite SQLite di-gate `#![cfg(not(feature = "postgres"))]`.

## Anatomi suite (`tests/<fitur>_smoke.rs`)

Semua suite memakai kerangka yang sama — **salin dari suite terdekat**, jangan
menulis dari nol:

```rust
#![cfg(not(feature = "postgres"))]
//! Smoke test <fitur> — mirror `app/api/<fitur>/*`: apa yang divalidasi.

use axum::{body::{to_bytes, Body}, http::{header, Request, StatusCode}};
use ravaa_server::{build_app, config::{Config, CorsOrigins}, db, state::AppState};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;            // .oneshot() — router tidak butuh server beneran

fn test_config(db_path: PathBuf) -> Config { /* literal lengkap, port: 0 */ }
fn json_body(v: Value) -> Body { Body::from(serde_json::to_vec(&v).unwrap()) }
async fn body_json(res: axum::response::Response) -> Value { /* … */ }
async fn login(app: &axum::Router, email: &str, password: &str) -> String { /* cookie token */ }
fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) { /* db unik per proses */ }
```

Poin penting:
- **`Config` diisi literal** (semua field) — jangan `Config::from_env()` supaya
  test tidak membaca `.env` developer.
- **Router di-`oneshot`** langsung: tidak perlu bind port, tidak saling bentrok.
- **DB unik per suite/proses** (`std::process::id()` + tag) supaya test paralel
  tidak tabrakan. Bersihkan file lama di awal (`remove_file`).
- Migrasi jalan otomatis lewat `db::sqlite::connect()` — jangan panggil migrasi manual.
- Insert user test butuh hash bcrypt valid (cost sama dengan produksi). Contoh
  seeding ada di `tests/admin_smoke.rs::insert_user`.
- Assertion pada envelope: `assert_eq!(v["success"], true)`,
  `assert_eq!(v["error"], "…")`, dan status code via `res.status()`.

## Jenis suite yang ada

`admin_smoke`, `admin_storage_smoke`, `auth_smoke`, `backup_smoke`,
`bulk_smoke`, `calendar_smoke`, `comments_tags_smoke`, `content_smoke`,
`cron_trash_smoke`, `docs_smoke`, `duplicates_smoke`, `folder_download_smoke`,
`groups_smoke`, `mobile_auth`, `notes_smoke`, `pg_smoke`, `phase2_smoke`,
`profile_smoke`, `search_smoke`, `share_smoke`, `share_trash_smoke`,
`thumb_smoke`, `todos_smoke`, `upload_folder_smoke`, `upload_smoke`,
`versions_smoke`, `webdav_smoke`, `wopi_smoke`.

## Menambah test untuk rute baru

1. Buat `tests/<fitur>_smoke.rs` dengan kerangka di atas.
2. Alur minimal: **login → panggil rute baru → assert envelope → negative case**
   (tanpa sesi → 401; milik orang lain → 403/404; input kosong → 400).
3. Untuk rute yang butuh data awal, insert baris via `sqlx` ke pool test
   (lihat `insert_user`).
4. Pastikan `docs_smoke` tetap lulus (rute sudah terdaftar di `docs.rs`).

## Saat test gagal

- **Gagal di awal "membuka db" / "no such table"** — migrasi tidak jalan:
  cek nama file `migrations/` dan `db::sqlite::connect`.
- **`docs_smoke` "path hilang"** — rute belum masuk `ApiDoc::paths` (`docs.rs`).
- **Test mengaku 401 padahal sudah login** — cookie tidak dibawa; pakai helper
  `login()` dan set header `cookie`.
- **Test saling mengganggu** — pakai `tmp_db(tag)` unik; jangan pakai
  `data/ravaa.db` produksi.
- **`pg_smoke` gagal "connection refused"** — bukan failure: suite ini auto-skip
  bila server PG tak terjangkau (by design).
- **Flaky waktu/retensi** — jangan andalkan `now()` vs `retention` tanpa
  kontrol; manipulasi timestamp di DB langsung bila perlu.
