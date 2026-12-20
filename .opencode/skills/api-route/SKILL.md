---
name: api-route
description: Checklist end-to-end menambah endpoint API baru di ravaa-drive Rust — handler, registrasi router lib.rs, anotasi utoipa + ApiDoc docs.rs (dicek docs_smoke), query ganda backend, dan smoke test. Use saat user minta "tambah rute", "tambah endpoint", "tambah API", "nambah fitur backend".
---

# Menambah Rute API (end-to-end)

Rute baru gagal build/test bila salah satu langkah terlewat. Urutan wajib:

## 1. Handler

- Lokasi: `crates/ravaa-server/src/<fitur>/routes/<nama>.rs` (fitur besar) atau
  `<fitur>.rs` (fitur kecil, mis. `notes.rs`, `calendar.rs`).
- Ekspor publik di `routes/mod.rs` / `mod.rs` fitur.
- Format file:
  ```rust
  //! `POST /api/fitur/x` — satu kalimat fungsi; mirror `app/api/...` bila porting.
  ```
- Signature standar:
  ```rust
  pub async fn handler(
      State(state): State<AppState>,
      Extension(user): Extension<AuthUser>,   // hanya bila butuh sesi
      Json(body): Json<Body>,
  ) -> ApiResult<Json<Value>>
  ```
- Error lewat `ApiError` (`bad_request`, `unauthorized`, `forbidden`,
  `not_found`, `conflict`, `too_many_requests`, `internal`). Jangan `unwrap()`.
- Sukses: `Json(json!({ "success": true, "data": { … } }))`; angka besar tetap
  **string**.

## 2. Anotasi OpenAPI

```rust
#[utoipa::path(
    post,
    path = "/api/fitur/x",
    tag = "files",                       // lihat daftar tag di docs.rs
    security(("ravaa_session" = [])),    // bila butuh sesi
    request_body = Body,
    responses(
        (status = 200, description = "OK", body = Value),
        (status = 400, description = "Validasi gagal", body = Value),
    )
)]
```
Tag yang tersedia: `system`, `auth`, `profile`, `activity`, `groups`, `notes`,
`todos`, `files`, `share`, `admin`, `calendar`.

## 3. Registrasi router — `src/lib.rs`

Pilih rakitan yang tepat:

| Rakitan | Untuk |
|---|---|
| `api_public` | tanpa sesi: health, login, share token publik, cron (dengan secret), WOPI, docs |
| `api_protected` | butuh cookie/Bearer: hampir semua rute data |

```rust
.route("/api/fitur/x", post(fitur::routes::x::handler))
```
- Param path Axum 0.8 pakai `{id}`, bukan `:id`.
- Rute dengan konfigurasi cfg (contoh: calendar) — tulis dua blok
  `#[cfg(not(feature = "postgres"))]` / `#[cfg(feature = "postgres")]`.

## 4. Daftar di `src/docs.rs` (WAJIB)

Ada **dua** `#[derive(OpenApi)] struct ApiDoc`:
- baris ±172 → `#[cfg(not(feature = "postgres"))]` (**ikutkan rute calendar**)
- baris ±339 → `#[cfg(feature = "postgres")]` (tanpa rute calendar)

Tambahkan path keduanya di `paths(…)` (atau hanya blok non-postgres bila rute
bertanda `cfg(not(postgres))`). Macro `common_paths!` ada tapi tidak dipakai —
daftarkan eksplisit seperti file di sekitarnya.

> `tests/docs_smoke.rs` memvalidasi path `lib.rs` muncul di spesifikasi →
> langkah ini paling sering bikin test merah.

## 5. Smoke test

Salin pola `tests/notes_smoke.rs` (atau suite terdekat) ke
`tests/<fitur>_smoke.rs` — lihat skill `testing`.

## 6. Verifikasi

```bash
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH
cargo fmt --check && cargo clippy --all-targets -- -D warnings
cargo test --test docs_smoke && cargo test
```

## 7. Frontend (bila ada UI)

- Halaman di `frontend/src/pages/`, route di `App.tsx`.
- Fetch hanya via `@/lib/api`; jangan `fetch` mentah.
- `cd frontend && npm run build` harus lulus.

## Jebakan yang sering terjadi

- Lupa `docs.rs` → `docs_smoke` gagal ("path hilang").
- Query pakai `?` lalu build `--features postgres` gagal → lihat `db-dual-backend`.
- Memakai `#[derive(Deserialize)]` tanpa `rename` → body `folderId` (camelCase)
  tidak pernah terisi; kolom DB Prisma camelCase harus di-quote.
- Lupa `Extension(AuthUser)` pada rute protected → 401/403 tak terduga.
