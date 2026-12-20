---
name: ravaa-drive-rs
description: Guide utama mengembangkan ravaa-drive versi Rust (Axum + SQLite/PostgreSQL + React SPA). Use saat menulis atau mengubah kode server/frontend — struktur modul, pola handler, auth, data model, dan langkah verifikasi. Triggers pada "ravaa", "tambah fitur", "file grid", "upload", "share", "trash", "notes", "calendar", "handler", "modul".
---

# Ravaa-Drive Rust — Development Guide

## Sebelum mulai

1. Baca `.opencode/agent/AGENT.md` — panduan otoritatif (struktur, konvensi,
   troubleshooting).
2. Skill terkait: `api-route` (nambah endpoint), `db-dual-backend` (SQL ganda),
   `testing` (smoke test), `frontend` (React), `quality-deploy` (gate + build).
3. Selalu akhiri dengan `cargo fmt --check` + `cargo clippy --all-targets --
   -D warnings` + `cargo test`.

## Peta cepat keinginan umum

| Ingin… | Ke mana |
|---|---|
| Endpoint baru | `src/<fitur>/routes/*.rs` → daftar di `lib.rs` + `docs.rs` → `tests/*_smoke.rs` |
| Query SQL | `src/<fitur>/queries.rs` atau inline — **dua varian cfg** (lihat `db-dual-backend`) |
| Helper ID/time | `util::new_id()` (cuid Prisma), `db::prisma_now()` / `db::parse_dt()` |
| Error | `error::ApiError::{bad_request, unauthorized, forbidden, not_found, conflict, …}` |
| Cek sesi/role | `AuthUser` (Extension) + `resolve_actor` untuk jalur share/token |
| Gate plugin | `plugin::has_plugin` / `require_plugin` (admin selalu lolos) |
| Statistik storage | `files::routes::stats` (`/api/files/storage-stats`) |
| Halaman baru | `frontend/src/pages/X.tsx` + route di `frontend/src/App.tsx` |
| Konvensi UI | `frontend/src/components/ui/` — pakai wrapper yang sudah ada |

## Pola handler standar

```rust
//! `POST /api/folders` — buat folder; mirror `app/api/folders/route.ts` lama.

use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub name: Option<String>,
    #[serde(rename = "parentId")]
    pub parent_id: Option<String>,
}

#[utoipa::path(post, path = "/api/folders", tag = "files",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "OK", body = Value)))]
pub async fn create(
    State(state): State<AppState>,
    Json(body): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let name = body.name.unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("Folder name is required"));
    }
    // … query ganda backend di sini …
    Ok(Json(json!({ "success": true, "data": { "folder": /* … */ } })))
}
```

- Setiap file rute diawali doc-comment `//!` yang menyebut mirror rute Next.js
  lama bila ada.
- `State<AppState>` untuk akses `state.db` (pool) dan `state.config`.
- Untuk jalur publik yang diverifikasi manual (share token, cron secret, WOPI),
  guard ditulis di dalam handler — bukan di router.

## Auth singkat

- Cookie `token` (JWT HS256) ATAU `Authorization: Bearer <jwt>`; mobile pakai
  token `ravaa_` + SHA-256 tersimpan di `ApiToken`.
- `AuthUser { id, email, role, … }` di-`Extension` setelah guard.
- Rute di `api_protected` sudah dicek sesinya, tetapi **cek kepemilikan
  resource** (`ownerId`) tetap wajib di handler.
- Rate-limit login: `state.login_attempts` (per email, `MAX_LOGIN_ATTEMPTS` /
  `LOGIN_LOCKOUT_MINUTES`) → 429.

## Data model cepat

- Tabel & kolom gaya Prisma (di-quote): `User`, `Folder`, `File`, `FileVersion`,
  `Share`, `Notebook`, `Note`, `Todo`, `Comment`, `Tag`, `Activity`,
  `ApiToken`, `AppSettings`, `UserPlugin`, `Calendar*`, `Group*`.
- `Folder` & `File` = **soft delete** (`isTrashed`); permanent lewat
  `files::lifecycle`.
- `Share` tunggal: `shareableType` + `shareableId`; `sharedWithId = NULL` →
  link publik via `shareToken`.
- ID selalu `util::new_id()` (format cuid `c…`).

## Frontend cepat

- Halaman → `frontend/src/pages/`, route di `frontend/src/App.tsx`.
- Fetch API hanya via `@/lib/api` (`getJson`/`postJson`/…).
- Grid/list file butuh `<SelectionProvider>`; overlay butuh
  `data-modal-overlay="true"`.
- Ikon file/folder = `KoraFolderIcon`/`KoraFileIcon`; ikon aksi = Lucide.

## Checklist akhir

- [ ] `cargo fmt --check` · `cargo clippy --all-targets -- -D warnings` · `cargo test`
- [ ] Rute baru terdaftar di `lib.rs` + `docs.rs`
- [ ] Skema baru: `migrations/` + `migrations_postgres/` + `prisma/schema.prisma`
- [ ] `npm run build` bila menyentuh frontend
- [ ] Tidak ada `unwrap()` di jalur request; response `{success, data|error}`
