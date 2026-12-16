# Migrasi Ravaa-Drive: Next.js/TypeScript → Rust

**Tujuan:** menghapus Node.js sepenuhnya agar ringan di mini PC Atom D2700 / RAM 1,9 GB
(ravaa@192.168.10.21), tanpa mengurangi fitur. Referensi mesin: OxiCloud (Rust/Axum),
±106 MB RSS untuk seluruh suite.

## Keputusan arsitektur (final)

| Aspek | Keputusan | Alasan |
|---|---|---|
| Backend | Rust + Axum + tokio, 1 binary | Tanpa Node.js, RSS kecil |
| Database | **SQLite** (sqlx, WAL) | Tanpa proses DB terpisah; data Prisma lama kompatibel langsung |
| Frontend | **React SPA (Vite)** disajikan oleh binary Rust | UI/UX dipertahankan ±90%; build jadi file statis, tidak ada server render |
| Plugin runtime TS | **Dibuang** — fitur (notes/tasks/photos/office) ditanam sebagai modul Rust biasa | Loader `plugins/*/src/api` tidak bisa jalan di Rust |
| Pinjam kode OxiCloud | Boleh (lisensi MIT): pola thumbnail, dedup, storage safety, WOPI, auth | Tidak mengulang dari nol |

## Layout repo

Repo baru ini (`/home/seira/Projects/ravaa-drive-rust`) berdiri sendiri.
Kode Next.js lama **tidak dipindah** — tetap di
`/home/seira/Projects/ravaa-drive` (branch `beta`) sebagai sumber bacaan
saat porting; repo lama dibiarkan utuh sampai cutover selesai.

```
ravaa-drive-rust/
├── Cargo.toml              # workspace Rust
├── crates/ravaa-server/    # binary axum: API + static SPA + WOPI
│   └── src/
│       ├── main.rs, config.rs, state.rs, error.rs
│       ├── db/             # pool sqlx + migrations/ (skema identik Prisma)
│       ├── auth/           # JWT cookie + API token ravaa_ + bcrypt
│       ├── files/          # upload (multipart + chunk), download, trash, versi, zip
│       ├── share/          # share polymorphic, token link, permission tree walk
│       ├── notes/, todos/, photos/, search/, activity/, admin/, wopi/
│       └── web/            # serving SPA statis (rust-embed / ServeDir)
├── frontend/               # Vite + React + Tailwind 4 (diport dari app/ & components/ lama)
├── prisma/schema.prisma    # disalin dari repo lama — sumber kebenaran skema DB
├── data/                   # runtime: uploads/, backups/, ravaa.db (gitignored)
└── MIGRATION.md, Dockerfile, docker-compose.home.yml
```

Referensi kode lama: `../ravaa-drive/{app,components,lib,hooks,plugins,prisma,public}`.

Port tetap **2713**, cookie tetap `token`, JWT HS256 claim `id/email/role` 7 hari,
token Android tetap `ravaa_`+SHA-256 — sesi & klien lama tetap valid.

## Fase

### Fase 1 — Core (bisa dipakai & diukur RAM-nya)
- [x] Workspace Rust (lib+bin, `cargo fmt`/`clippy -D warnings`/`test` bersih) — Dockerfile multi-stage menyusul
- [x] DB: pool sqlx SQLite (WAL, FK on, 4 koneksi), migrasi **idempoten identik DDL Prisma** —
      teruji membuka `dev.db` lama apa adanya (4 user, 87 file utuh, `_sqlx_migrations` distempel)
- [x] Auth: `login/logout/me` + middleware guard (cookie `token` HS256 7 hari kompatibel-jose,
      Bearer, token `ravaa_`+SHA-256, bcryptjs-compat $2a$/$2b$, lockout 5/15 in-memory)
- [x] Auth sisa: `token` (buat token Android), `mobile-login`
- [x] Files: list folder (cursor pagination + share-ancestor), create, upload multipart + **chunk resumable**, download, raw, rename, trash/restore/purge 30 hari, folders CRUD —
      smoke E2E lulus (409 `conflict.name`, keep-both, overwrite→versi, Range 206/ETag 304, quota 400)
- [x] Share CRUD: create (LINK/email/group), list `?fileId=`, revoke/hapus, bulk-remove, `files/shared` —
      test `share_smoke` lulus; quirk dipertahankan: shareToken LINK = `randomBytes(16)` hex 32-char,
      body `visibility`/`password`/`expiresAt`/`maxViews` diabaikan route (variabel mati), DELETE balas
      `{success:true}` tanpa data
- [x] Share resolve `GET /api/shared/{token}` (publik, branch `?folder=`/`?file=`,
      expiry→410, note→410; quirk: `revokedAt`/`maxViews` tak dicek di rute ini) —
      test `shared_resolve_flow` lulus
- [x] Activity log (fire-and-forget)
- [x] Frontend Vite Fase 1: **batch A–D** — 18 fondasi providers/ui/hooks/lib, layout shell+
      sidebar+header+mobile-nav+idle-logout, 19 komponen drive, 7 halaman (drive, folder/:id,
      trash, recent, starred, shared, profile) + wiring route SPA (DashboardShell + guard) —
      `npm run build` ✓, oxlint 0 error; sisa: halaman preview/shared-link publik, photos/notes/todos
- [x] Upload quota delta + storageUsed (`storageUsed` update = no-op, ikut quirk lama)
- [x] Fix byte-match susulan: datetime response = `toISOString()` ala Prisma (`Z`, 3 digit ms),
      `?limit` files negatif = `|n|` sebagai LIMIT (empiris, bukan 500), NaN → pesan
      `"Internal server error"`, `parseInt` radix-auto `0x/0b/0o` (chunk tetap radix 10),
      tema `globals.css` + aset ikon `public/icons/kora` dipulihkan

### Fase 2 — Fitur penuh
- [x] Batch 1 endpoint (menutup 404 sidebar): `GET /api/user/plugins` (admin → daftar tetap,
      user → `UserPlugin` enabled, urutan = index unique ala Prisma), `GET /api/files/storage-stats`
      (live SUM file+versi, 7 kategori + percent float IEEE persis, largest-10 `fileSize` number,
      urutan kunci persis; fallback `RAVAA_SERVICE_URL` tak dipetakan — route itu tak ada di repo
      lama), `GET /api/activity` (limit empiris: default 50, cap 100, NaN → 500, negatif = `|n|`,
      filter `targetId`/`targetType`, include `user {email,fullName}`, non-admin hanya milik
      sendiri) — test `phase2_smoke` lulus (3 skenario)
- [x] Batch 2 — **preview & editor teks** (bug "klik 2× text kembali ke folder"): route
      `PUT /api/files/{fileId}/content` (guard izin owner/editor + share-token `edit` tanpa cek
      `revokedAt`, concurrency guard `updatedAt` → 409, kuota delta, backup bytes lama jadi
      FileVersion **path unik** + in-place write + prune 10 + rollback fs bila transaksi DB gagal,
      400 non-string, 413 > 1 MB, `updateUserStorage` no-op), varian error
      `ApiError::PayloadTooLarge`; frontend halaman `Preview.tsx` (full-screen tanpa shell,
      ←/→ sibling, Escape dobel = keluar edit lalu tutup, star/share/versions/download/trash,
      lightbox `PhotoLightbox` + route `/preview/:fileId` di App.tsx) — test `content_smoke`
      lulus, E2E Playwright: klik 2× → `/preview/{id}`, edit → Save persist setelah buka ulang,
      Escape → folder, 0 pageerror
- [x] Batch 3 — **notes & tasks**: helper `plugin.rs` (`hasPlugin`/`requirePlugin` — admin lolos,
      user wajib `UserPlugin enabled=1`, gagal → 403 `"Plugin {id} not enabled for this user"`;
      quirk: gate hanya di collection routes, rute `[id]` TANPA cek plugin). Backend `notes.rs`
      (12 handler): notebooks GET (include `children` 1 tingkat)/POST (validasi kedalaman maks
      3 level, self-check dulu), PATCH collection (self-check sebelum parent + `slice` name 100 /
      color 20) **beda** dari PATCH `[id]` (parent dulu, `String()` mentah tanpa slice), DELETE
      (note → All Notes, anak → parent terhapus), `GET /api/notes` (limit
      `Math.min(parseInt(raw||"100"),100)`: NaN → 500 `"Internal error"` (pesan khas rute ini),
      negatif → `|n|` LIMIT, `limit=0` → kunci `nextCursor` hilang dari JSON, cursor telanjang,
      keyset ROW_NUMBER `isPinned DESC, updatedAt DESC`), POST (`title||"Untitled"` slice 200,
      content slice 100k, tags slice 500, notebookId validasi → 400), GET `[id]` (+`notebook`
      include selalu ada, `null` bila tanpa), PATCH (lookup dulu → 404 sebelum baca body, trim
      title, `updatedAt` bump), DELETE soft / `permanent` / `restore`. `todos.rs` (8 handler):
      lists GET (+`_count.todos`)/POST (name slice 100), PATCH (color non-string → 500 ala
      Prisma), DELETE (FK `Todo.listId` SET NULL), `GET /api/todos` (urutan
      `isCompleted ASC, priority DESC, dueDate ASC, createdAt DESC` — priority teks → DESC
      leksikografik MEDIUM>LOW>HIGH, quirk dipertahankan), POST (priority whitelist fallback
      MEDIUM, `dueDate` Invalid Date → 500, activity `create`/`todo` fire-and-forget), PATCH
      (priority invalid diabaikan, `dueDate` falsy → NULL), DELETE hard. Frontend `Notes.tsx`
      (port 1237 baris: auto-seed panduan, tree notebook drag&drop 2 level, toolbar markdown +
      undo/redo per note, preview ReactMarkdown+rehype-sanitize (task checkbox inline),
      internal link `[[..]]`, context menu, chips tags, trash/restore/permanent) + `Todos.tsx`
      (215 baris), `move-note-dialog`, `share-note-dialog` (deps baru `rehype-raw`,
      `rehype-sanitize`), route `/notes` + `/todos` di App.tsx, baris `UserPlugin` notes/tasks
      disisipkan untuk user demo — test `notes_smoke` + `todos_smoke` lulus, gate
      fmt/clippy/test hijau, E2E Playwright: seed → edit → Save persist setelah reload, buat
      note/notebook/list/task, toggle completed persist, 0 pageerror, 0 API error
- [ ] Photos timeline + **thumbnail** (image + fast_image_resize + shrink-on-load JPEG, disk cache — pola OxiCloud)
- [ ] Search (SQLite FTS5, ganti LIKE), content index
- [ ] Recent/starred/shared/duplicates (SHA-1 lazy)/storage-stats
- [ ] Comments/tags, bulk ops (delete/move/share/download ZIP)
- [ ] Versions (max 10), copy tree, multi storage-location
- [ ] Profile/avatar, admin (users/settings/tokens/storage-locations/stats)
- [ ] PWA `sw.js`, idle logout, Ctrl+K — pindah apa adanya

### Fase 3 — Integrasi & cutover
- [ ] WOPI (CheckFileInfo/GetFile/PutFile, JWT 24h, discovery) → Collabora
- [ ] Migrasi data: baca DB Prisma lama langsung (skema sama) + `data/uploads`
- [ ] Backup (sqlite online-backup + tar uploads), systemd timer / compose
- [ ] Docker `compose.home.yml` baru: 1 container app (+ Collabora), tanpa Node
- [ ] Ukur RSS idle/beban di Atom → target ≤ OxiCloud
- [ ] Cutover: repo lama (`../ravaa-drive`) diarsipkan, deploy pakai repo baru ini

## Konvensi
- Endpoint mempertahankan path & bentuk JSON lama agar frontend port minimal.
- Rust: `cargo fmt --check`, `cargo clippy -- -D warnings`, test per modul.
- Frontend: komponen dipindah ke `frontend/src/`, ganti `next/link`→`react-router`,
  `useRouter`→hooks router, data-fetching → `fetch()` API.
- Risiko: chunk upload, share tree-ancestor walk, quota delta di 3 jalur
  (upload/version/WOPI) — port hati-hati, tulis test.
