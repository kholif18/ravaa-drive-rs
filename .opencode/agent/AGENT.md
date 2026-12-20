---
name: agent
description: Panduan konvensi proyek ravaa-drive (Rust/Axum + React SPA) — baca sebelum menulis atau mengubah kode. Menjelaskan struktur direktori, gaya kode Rust, aturan query ganda SQLite/PostgreSQL, registrasi rute + OpenAPI, pola frontend, dan checklist verifikasi. Triggers pada "ravaa", "struktur folder", "konvensi", "cara nambah rute", "cara nambah migrasi", "gaya kode".
mode: all
color: "#7dd3fc"
---

# Ravaa-Drive (Rust) — AI Agent Guide

Panduan otoritatif untuk mengembangkan repo ini. File `AGENTS.md` di root hanya
ringkasan singkat + rujukan ke sini.

## Ringkasan proyek

Cloud file personal self-hosted — pengganti total backend Next.js/Node.js lama
(repo lama: `github.com/kholif18/ravaa-drive`, private) dengan **1 binary Rust**
(Axum + SQLite) + **SPA React** (Vite) yang disajikan langsung oleh binary
tersebut. Dirancang untuk mini PC bertenaga rendah (Atom D2700, RAM 1,9 GB).

- **Bahasa user**: komunikasi dalam Bahasa Indonesia → balas dalam Bahasa
  Indonesia kecuali user menulis English.
- **Git policy**: JANGAN commit/push kecuali user secara eksplisit minta
  ("commit", "push ke git"). Diminta → cek `git status`, stage hanya file yang
  memang berubah, pakai pesan singkat mengikuti gaya repo (`feat:`/`fix:`/`docs:`).
- **Skema DB identik dengan Prisma lama** (`prisma/schema.prisma` = sumber
  kebenaran) — jangan mengubah nama tabel/kolom seenaknya.

## Tech stack

| Lapis | Teknologi |
|---|---|
| Server | Rust 2021, Axum 0.8, Tokio, Tower-HTTP |
| DB | SQLite (default) / PostgreSQL (feature `postgres`), sqlx, WAL |
| Auth | Cookie `token` JWT HS256 (7 hari), token Android `ravaa_`+SHA-256, bcrypt |
| Frontend | React 19 + Vite 8 + Tailwind CSS 4 + TypeScript 7, SPA di `frontend/` |
| Icons | Kora (full-color, folder/tipe file) + Lucide (aksi UI) |
| Office | Collabora/WOPI (`src/office.rs`, `src/wopi.rs`) |
| Dokumen API | utoipa → `/api/docs/openapi.json` + Swagger UI `/api/docs` |
| Deploy | Docker, systemd (`deploy/`), backup via subcommand `ravaa-drive backup` |

## Arsitektur

```
Browser ──► ravaa-drive (binary tunggal)
             ├── /api/*     → Axum (auth, files, share, notes, calendar, …)
             ├── /*         → SPA React statis (frontend/dist, fallback index.html)
             └── SQLite     → data/ravaa.db (WAL) + data/uploads/
```

- **Tanpa Node.js, tanpa proses DB terpisah.** Target RSS idle ±20 MB (release).
- Router dibangun di `crates/ravaa-server/src/lib.rs::build_app` — dua rakitan:
  `api_public` (tanpa sesi) dan `api_protected` (guard sesi/Bearer/token share).

## Struktur direktori

```
ravaa-drive-rs/
├── AGENTS.md                    # Ringkasan + rujukan (auto-loaded OpenCode)
├── .opencode/
│   ├── agent/AGENT.md           # Panduan lengkap (file ini)
│   └── skills/*/SKILL.md        # Skill tugas spesifik (dev, api-route, db, testing, frontend, quality)
├── Cargo.toml                   # Workspace: members = ["crates/ravaa-server"]
├── crates/ravaa-server/
│   ├── Cargo.toml               # Feature: default=["sqlite"], postgres
│   ├── migrations/              # SQL idempoten SQLite (kompat Prisma)
│   ├── migrations_postgres/     # SQL versi PostgreSQL — WAJIB ikut diupdate
│   ├── src/
│   │   ├── main.rs              # bin `ravaa-drive`: subcommand backup|migrate-to-postgres|serve
│   │   ├── lib.rs               # build_app() — DAFTAR SEMUA RUTE DI SINI
│   │   ├── config.rs            # Config::from_env() (dotenvy, validasi)
│   │   ├── state.rs             # AppState { config, db, login_attempts }
│   │   ├── error.rs             # ApiError / ApiResult + bentuk JSON error
│   │   ├── db/                  # mod sqlite, postgres, migrasi, helper datetime
│   │   ├── docs.rs              # ApiDoc (utoipa) + handler /api/docs
│   │   ├── util.rs              # new_id() — format cuid Prisma (c + 24 base36)
│   │   ├── auth/                # routes, jwt, queries, password_compat, LoginAttempts
│   │   ├── files/               # routes/* (satu file per rute), lifecycle, storage, naming
│   │   ├── notes.rs, todos.rs, calendar.rs, google_calendar.rs, groups.rs, …
│   │   ├── admin/, webdav/, wopi.rs, office.rs, backup.rs, migrate.rs, plugin.rs
│   │   └── web/                 # penangan statis SPA
│   └── tests/                   # *_smoke.rs — integration test (tower oneshot)
├── frontend/
│   ├── src/
│   │   ├── pages/               # 21 halaman (Drive, Folder, Preview, Calendar, …)
│   │   ├── components/          # ui/ drive/ layout/ notes/ providers/ auth/
│   │   ├── hooks/               # use-area-selection, use-keyboard-shortcuts, …
│   │   └── lib/                 # api.ts (getJson/postJson), utils.ts (cn), sort, …
│   └── dist/                    # hasil build — disajikan binary (gitignored)
├── prisma/schema.prisma         # Salinan skema lama — sumber kebenaran skema
├── plugins/                     # Sumber plugin TS lama (notes/office/photos/tasks) — referensi porting
├── deploy/                      # systemd unit + timer (service/backup/cron)
├── docker-compose.*.yml, Dockerfile
└── data/                        # Runtime: ravaa.db, uploads/, thumbs/ (gitignored)
```

## Aturan penulisan kode — Rust

### Gaya umum
- **Doc comment `///`/`//!` dalam Bahasa Indonesia**, menjelaskan *kenapa* dan
  quirk kompatibilitas dengan kode Next.js lama (lihat gaya di `error.rs`,
  `config.rs`). Kode yang meniru perilaku lama WAJIB menyebut mirror-nya.
- Naming: module & fungsi `snake_case`, type `PascalCase`, konstanta
  `SCREAMING_SNAKE_CASE`, file module `snake_case.rs`.
- **Jangan `unwrap()`/`expect()` di jalur request** — pakai `?` + `ApiError`.
  `unwrap()` hanya boleh di dalam `mod tests` atau pada nilai yang terbukti aman
  (komentar harus menjelaskan).
- Setiap fungsi rute pakai `ApiResult<impl IntoResponse>` (atau
  `ApiResult<Response>` bila perlu set header/cookie) dan `#[utoipa::path]`.
- Serde: kolom DB camelCase Prisma dipetakan dengan `#[serde(rename = "...")]`,
  bukan mengganti nama field.

### Bentuk response (WAJIB identik dengan API lama)
```rust
// sukses
Json(json!({ "success": true, "data": { /* payload */ } }))
// gagal — lewat ApiError (error.rs), BANGUN DENGAN helper-nya
return Err(ApiError::bad_request("Folder name is required"));
return Err(ApiError::conflict("File already exists"));
```
- Pesan error pakai bahasa yang sudah ada di rute sekitarnya (campur
  Indonesia/English itu normal — jangan "memperbaiki" pesan yang sudah ada,
  frontend/Android bisa bergantung pada teksnya).
- Angka besar (`fileSize`, `storageLimit`, `storageUsed`) ter-serial sebagai
  **string** di JSON — jangan diubah ke number.
- `serde_json` dibangun dengan fitur `preserve_order` → urutan kunci JSON =
  urutan kolom Prisma. Jangan mengandalkan urutan alphabet.

### Query SQL ganda backend (RAWAN BUG)
Setiap query harus punya dua varian. Pola yang dipakai repo ini:
```rust
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_X: &str = "SELECT id, email FROM \"User\" WHERE email = ?";

#[cfg(feature = "postgres")]
pub const SELECT_X: &str = "SELECT \"id\", \"email\" FROM \"User\" WHERE email = $1";
```
Aturan:
1. Placeholder `?` (SQLite) vs `$1` (PostgreSQL).
2. Kolom camelCase selalu di-quote `\"createdAt\"` di varian PostgreSQL;
   di SQLite ikuti gaya file sekitarnya.
3. Ada juga `cfg!(feature = "postgres")` runtime (contoh di `plugin.rs`) untuk
   blok kecil — pilih satu gaya per file, jangan campur tanpa alasan.
4. `DbPool` di `state.rs` otomatis memilih tipe pool; **prefer PostgreSQL bila
   kedua feature aktif**.
5. Setelah menambah kolom/tabel: update **BOTH** `migrations/*.sql` DAN
   `migrations_postgres/*.sql`, plus `prisma/schema.prisma`.

### Menambah rute API (checklist ketat)
1. Buat handler di modul fitur, mis. `src/files/routes/foo.rs`, ekspor di
   `files/routes/mod.rs`.
2. Daftarkan di `src/lib.rs` — pilih `api_public` (tanpa sesi) atau
   `api_protected` (butuh sesi). Gaya: `.route("/api/...", get(handler))`.
3. **Daftarkan path yang sama di `src/docs.rs` → `ApiDoc::paths(...)`**.
   `tests/docs_smoke.rs` memvalidasi SEMUA rute `lib.rs` ada di spesifikasi —
   kalau lupa, test gagal.
4. Tulis smoke test di `tests/<fitur>_smoke.rs`.
5. Jalankan checklist verifikasi di bawah.

### Auth & akses
- Sesi: cookie `token` (HS256, claim `id/email/role`, 7 hari) atau header
  `Authorization: Bearer …`. Guard ada di middleware/router — handler tetap
  wajib cek kepemilikan resource (jangan percaya middleware saja).
- Rute publik yang butuh token alternatif (`?token=` share, `x-cron-secret`,
  `access_token` WOPI) menangani guard DI DALAM handler.
- Ada 3 fitur sekaligus (`sqlite`, `postgres`) — kompilasi default hanya
  sqlite. Uji juga `--features postgres` bila menyentuh query.

## Data model — gotchas

- **ID**: `util::new_id()` → format cuid Prisma (`c` + 24 char base36).
  Jangan pakai UUID untuk baris baru.
- Tabel memakai nama & kolom gaya Prisma (`"createdAt"`, `isTrashed`, …).
- `Folder` dan `File` sama-sama **soft delete** (`isTrashed`) → ada di trash;
  permanent delete lewat `files::lifecycle::{delete_folder_tree,
  delete_file_and_versions}` dan purge `clean_trash`.
- **`Share` SATU model** untuk file & folder: `shareableType` + `shareableId`,
  `sharedWithId` null = link publik (`shareToken`), `permission` view|edit.
- Versi file disimpan di `FileVersion` (maks 10, dipangkas
  `prune_old_versions`).
- Backup: `VACUUM INTO` — aman walau server menulis; uploads ikut disalin.

## Aturan penulisan kode — Frontend (`frontend/`)

- **Alias `@` → `src`** (sama seperti repo lama) — file hasil porting tidak
  perlu mengubah import.
- Selalu pakai helper `src/lib/api.ts`: `getJson` / `postJson` / `putJson` /
  `patchJson` / `deleteJson` (lempar `ApiError` bila `!success`; `getJson`
  mengembalikan `null` pada 401). Jangan `fetch` mentah ke `/api/*`.
- Conditional class: `cn()` dari `@/lib/utils` (clsx + tailwind-merge).
- Naming: file komponen/util `kebab-case.tsx|.ts`, ekspor `PascalCase`,
  boolean `is/has/can`, handler `handle*`, callback prop `on*`.
- Urutan file: imports → types → konstanta → helper → komponen utama → sub.
- Tailwind 4: tidak ada `tailwind.config`; token warna & `@custom-variant dark`
  ada di `src/index.css`. Kelas disusun layout → box → typography → visual →
  interactive. Cek mode gelap dengan pola `isDark` yang dipakai komponen
  sekitar.
- **Selection system** (arsitektur paling rapuh): halaman yang merender
  `FileGrid`/`FileList` WAJIB dibungkus `<SelectionProvider>`; item membawa
  `data-selectable-id`; overlay (Modal/DetailsPanel) WAJIB
  `data-modal-overlay="true"`. Detail di skill `frontend`.
- Setelah mengubah frontend: `npm run build` (`tsc -b && vite build`) harus
  lulus.

## Perintah

```bash
# ⚠️ Lingkungan mesin ini: tambahkan toolchain dulu (rustup user-space + gcc
#    ekstrak di /tmp/opencode — lihat skill `quality-deploy` bila PATH kosong)
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH

cargo run                                    # server dev di :2713
cargo build && cargo build --release          # debug / release
cargo fmt --check                            # WAJIB 0 diff
cargo clippy --all-targets -- -D warnings    # WAJIB exit 0
cargo test                                   # unit + semua smoke test
cargo test --features postgres --test pg_smoke   # butuh server PG (auto-skip bila mati)

cd frontend && npm ci && npm run build        # SPA → frontend/dist
cd frontend && npm run dev                    # dev server :5173, proxy /api → :2713

./target/release/ravaa-drive backup           # snapshot DB + uploads
```

## Checklist verifikasi (sebelum selesai)

- [ ] `cargo fmt --check` bersih
- [ ] `cargo clippy --all-targets -- -D warnings` exit 0
- [ ] `cargo test` semua lulus (0 gagal)
- [ ] Rute baru terdaftar di **`lib.rs` DAN `docs.rs`** (dicek `docs_smoke`)
- [ ] Perubahan SQL: `migrations/` + `migrations_postgres/` + `prisma/schema.prisma`
- [ ] `npm run build` lulus (bila menyentuh `frontend/`)
- [ ] Tidak ada `unwrap()` baru di jalur request
- [ ] Response mengikuti `{success, data|error}` dan angka besar tetap string

## Troubleshooting

- **`Address already in use` (2713)** — ada sisa proses:
  `pgrep -af ravaa-drive` lalu kill. Jalankan server dengan `setsid nohup … &`
  agar PID-nya jelas.
- **`cc: command not found` saat build** — mesin ini tidak punya gcc bawaan;
  lihat `quality-deploy` untuk toolchain user-space.
- **`docs_smoke` gagal "path hilang"** — rute baru belum didaftarkan di
  `ApiDoc::paths` (`src/docs.rs`).
- **`items_after_test_module` (clippy)** — `mod tests` harus di akhir file.
- **DB lama error "no such column"** — migrasi jalan otomatis saat connect,
  tapi kalau skema berubah manual: hapus `data/ravaa.db*` (data dev) atau
  jalankan ulang migrasi; prod: cek `migrations/`.
- **Upload/preview bermasalah** — pastikan `data/uploads/` bisa ditulis dan
  `UPLOAD_DIR` di `.env` sesuai.
