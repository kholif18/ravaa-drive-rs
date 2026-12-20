# Ravaa-Drive (Rust) — Project Instructions

Panduan lengkap ada di **`.opencode/agent/AGENT.md`** (struktur direktori, gaya
kode Rust/Axum, aturan query ganda SQLite/PostgreSQL, registrasi rute + OpenAPI,
konvensi frontend, troubleshooting). **Baca file itu sebelum mengubah kode.**
Skill tugas spesifik ada di `.opencode/skills/` (`ravaa-drive-rs`, `api-route`,
`db-dual-backend`, `testing`, `frontend`, `quality-deploy`).

## Aturan keras

- **Bahasa**: balas user dalam Bahasa Indonesia (kecuali user menulis English).
  Doc comment di kode juga Indonesia.
- **Git**: jangan `commit`/`push` kecuali user eksplisit minta.
- **Verifikasi sebelum bilang selesai** (semua harus lulus):

```bash
export PATH=$HOME/.local/bin:$HOME/.cargo/bin:$PATH   # toolchain mesin ini (lihat skill quality-deploy)
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cd frontend && npm run build                            # bila menyentuh frontend/
```

- Rute baru **wajib** didaftarkan di `crates/ravaa-server/src/lib.rs` **DAN**
  `crates/ravaa-server/src/docs.rs` (`ApiDoc::paths`) — `docs_smoke` mengawasi.
- Perubahan skema SQL **wajib** di `migrations/` + `migrations_postgres/` +
  `prisma/schema.prisma` (skema identik dengan Prisma lama).
- Response API selalu `{ "success": true, "data": … }` /
  `{ "success": false, "error": … }`; angka besar (`fileSize`, `storageUsed`)
  tetap **string**.
- Server dev: `cargo run` → http://127.0.0.1:2713 (SPA sudah dibuild di
  `frontend/dist`).
