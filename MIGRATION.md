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
      `npm run build` ✓, oxlint 0 error; sisa: photos/notes/todos (sudah
      menyusul di batch berikutnya)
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
- [x] Batch 4 — **thumbnail & photos**: route `GET /api/files/{id}/thumb`
      (`files/routes/thumb.rs`) — kontrak route lama dipertahankan: akses mirror
      (`has_thumb_access`: sesi owner / `?token=` link share / folder ancestor shared;
      tanpa sesi & tanpa token → 404 `"Not found"`, ada tapi tanpa akses → 403
      `"Access denied"`, `?token=` kosong = JS falsy → tanpa token), ETag
      `"{id}-{size}-{mtimeMs}"` + 304 body kosong, SVG disajikan asli, generate gagal →
      sajikan **berkas asli** (fallback lama), non-gambar → 400 `"Not an image"` (teks
      polos, bukan JSON). Ekstensi poster: `video/*` **atau ekstensi video**
      (upload tanpa `Content-Type` → `octet-stream` tapi berisi mp4 — 3 video demo
      begitu) → frame via ffmpeg subprocess (`-ss 1` fallback `-ss 0`, scale 480 →
      PNG pipe) → jalur decode+encode gambar sama → cache WebP. Cache
      `<dirname(UPLOAD_DIR)>/thumbs/{id}.webp` invalidasi bila sumber lebih baru,
      tulis-atomic tmp+rename, dedup generate bersamaan per-file (registry Map),
      EXIF orientation (`kamadak-exif` → `image::apply_orientation` ala sharp),
      fit-inside 480 tanpa enlargement, Lanczos3 via `fast_image_resize`
      (`CpuExtensions::None` — jalur SIMD fir 0.4 panik alignment di build debug;
      scalar kualitas sama) dengan premultiply alpha anti-fringe, fallback resize
      `image` bila dimensi 0, encode `webp` q78 (deps `default-features=false`,
      hindari duplikat image 0.24). `GET /api/files/photos` (`photos.rs`): gate
      `requirePlugin("photos")` (403 `"Plugin photos not enabled for this user"`),
      query 200 `image/*` `isTrashed=0` `ownerId=sesi` `ORDER BY createdAt DESC`,
      `fileSize` BigInt→string, `dt_to_iso` ala Prisma, urutan kunci = select Prisma.
      Frontend: `VideoThumb` ganti `<video>` → `<img src=/thumb loading=lazy>` +
      overlay tombol Play (poster gagal → `<video>` preload metadata seperti lama;
      `mimeType` non-video & tanpa ekstensi video → tanpa request 400; **bug lama
      diperbaiki sadar**: `ref={ref}` tak pernah dipasang → observer mati, video
      selalu placeholder), port `Photos.tsx` (grid grouped per bulan, sticky header,
      block plugin) + route `/drive/photos`, `MobileActionsProvider` wajib (FileGrid),
      baris `UserPlugin` photos untuk user demo. Deps baru: `image 0.25`
      (default-features=false), `fast_image_resize 0.4`, `webp 0.3`,
      `kamadak-exif 0.6`, tokio +`process`. Test `thumb_smoke` (thumb_flow 14
      skenario akses/304/SVG/fallback korup/share token/poster octet-stream +
      photos_flow gate/filter/urut) lulus, gate fmt/clippy/test hijau, E2E
      Playwright: poster video + overlay play tampil (bukan `<video>`), sumber
      korup → ikon kora fallback, Pictures 5/5 thumb decode, Photos 4/4 decode
      grouped per bulan tanpa video bocor, 0 pageerror, 0 API error.
      **Ekstensi UI (di luar kode lama, disadari):** overlay play di
      `VideoThumb` kini interaktif — klik lingkaran play 1× → `/preview/{id}?play=1`
      (video autoplay di Preview), klik area thumbnail lainnya tetap seleksi
      seperti biasa (overlay `pointer-events-none`); guard: mode seleksi mobile
      & trash (`selectionOnly`) → play diperlakukan klik biasa. `Preview` autoplay
      hanya bila `?play=1` (klik 2× tetap tanpa autoplay). `useIsMobileView`
      diekstrak ke `src/hooks/use-is-mobile-view.ts` (dulu duplikat di
      file-grid/file-list). E2E `play-e2e.mjs`: play → autoplay `paused:false`,
      klik thumbnail → seleksi terbukti, klik 2× → preview tanpa query, 0 error
- [x] **Fix bug share+trash** (temuan di versi lama, keputusan: diperbaiki —
      deviasi sadar dari kode lama): file/folder yang di-trash owner **tak
      terlihat/diakses lewat share link** lagi. Titik tutup: `shared.rs`
      (`folder_full`/`folder_with_files` filter `isTrashed=0` untuk
      `files`+`children`; share file langsung trashed → 404 `"Share not found"`;
      root share trashed → 404 `"Folder not found"`; branch `?file=` cek
      `isTrashed` file + `folder_hidden_by_trash` rantai penuh), `share_link.rs`
      (`validate_link_access` tolak target trashed → 404 sebelum increment;
      `resolve_folder_token` tolak folder trashed → 404 `"Folder not found"` —
      ikut menutup upload/create via link ke folder trash), `bytes.rs`
      (`check_access`: pemilik tetap lolos; non-owner file trashed ATAU
      terkubur folder trash → 403), `thumb.rs` (`has_thumb_access` pola sama →
      403). Helper baru `permission::folder_hidden_by_trash` (error query →
      true/konservatif). Test `share_trash_smoke` (14 skenario: daftar/preview/
      raw/thumb/link-sesi/root-trash + restore sebagai pembuktian negatif) lulus;
      seluruh suite lama tetap lulus (quirk lain tak tersentuh).
- [x] **Search** — `GET /api/search` (batch 5): nama (LIKE, `ORDER BY name`
      ASC, take 20) + konten via `FileContentIndex` (snippet UTF-16 + 
      `matchStart` ala JS, ellipsis) + folder (**tanpa filter trashed** —
      quirk lama), merge name-before-content (`localeCompare` → case-insensitive
      + tie-break byte), `location` dari seluruh folder pemilik (`"My Drive"`
      fallback), <2 char UTF-16 → kosong, error → 500 `"Internal server error"`.
      Keputusan: tetap LIKE mentah (bukan FTS5) — mirror persis Prisma
      `contains` + konsisten dengan notes.rs; FTS5 tunda bila perlu kecepatan.
- [x] **Recent/starred** (batch 5) — `GET /api/files/recent` (`Number()`
      limit: falsy→50, clamp 1..200, hex `0x10`→16, pecahan → asumsi
      truncate; `updatedAt DESC`) & `/api/files/starred` (tanpa limit,
      `name ASC`). `storage-stats` sudah ada sejak batch 1.
- [x] **Comments + tags** (batch 9) — `files/routes/comments.rs` +
      `files/routes/tags.rs`: GET/POST komentar & tag **pemilik saja**
      (bukan `canEditFile` → 404 `"Not found"`, bukan 403);
      `String(body.content || "").trim().slice(0, 1000)` (koersi JS +
      UTF-16), `String(body.name || "").trim().slice(0, 30).toLowerCase()`,
      `color = body.color || "#3b82f6"` (truthy non-string → 500 ala
      Prisma validation), duplikat `(fileId, name)` → 409
      `"Tag already exists"`; komentar POST → activity `comment`
      fire-and-forget `details: { content }`; DELETE komentar cek
      `fileId` + `userId` (404), DELETE tag **tanpa cek file**
      (`tagId or name required` → findFirst id-dulu-lalu-name → cek
      `userId`), respons hapus `{ success: true }` tanpa `data`.
      Test `comments_tags_smoke` (2 test, 40+ skenario) lulus; smoke
      live lulus.
- [x] **Duplicates (SHA-1 lazy)** (batch 10) —
      `GET /api/files/duplicates` (`files/routes/duplicates.rs`): file
      milik sesi non-trashed `updatedAt DESC`; hashing lazy batch 200
      (`HASH_BATCH_SIZE`) per permintaan — SHA-1 streamed 64 KiB (crate
      `sha1`), gagal baca bytes → dilewati tanpa hash, `remainingToHash`
      dihitung setelah batch; grup hash identik (urutan kemunculan
      pertama ala Map JS), urut `size * count` DESC (float JS, sort
      stabil); `fileSize` di respons **number** (`Number()` Prisma BigInt
      — route ini tanpa `sanitizeBigInt`), `updatedAt` ISO; error → 500
      `"Failed to scan duplicates"`. Halaman FE
      `frontend/src/pages/Duplicates.tsx` + route `/drive/duplicates`
      (sidebar sudah menautkan tapi route tak ada — kasus sama dengan
      Activity). Test `duplicates_smoke` (2 test: alur + batch 205 file)
      lulus; E2E Playwright lulus (grup tampil, checkbox → tombol Delete,
      Keep newest, 0 error).
- [x] **Bulk ops + copy** (batch 6) — `POST /api/files/bulk-delete`,
      `/bulk-move`, `/bulk-share`, `/bulk-download`, `/copy` (mirror persis).
      Quirk dipertahankan: `deleted` = panjang array klasifikasi awal (folder
      milik orang lain tetap dihitung walau update 0 baris; view-only file
      tak terklasifikasi); bulk-move folder trashed tak ikut, cek
      "folder into itself" → "own subfolder" berurutan, file orang lain
      hanya dalam pohon owner sama; bulk-share re-aktivasi
      `recipientRemovedAt = null` TANPA menghitung `shared`; copy → nama
      `"base - Copy.ext"` / `"base - Copy (n).ext"` (splitName `dot > 0`),
      byte disalin ke lokasi storage paling lega, folder rekursif (anak
      folder ikut walau trashed), kuota cek `storageUsed` stale; ZIP
      streaming level 9 (`zip` crate `new_stream`, tanpa buffer penuh),
      path entri = rantai nama folder, `safeName` `\/:*?"<>|` → `_`,
      404 `"No accessible items"` / `"No downloadable files"`.
      Test `bulk_smoke` (5 test: delete/move/share/copy/download termasuk
      isi ZIP terverifikasi) lulus.
- [x] **Versions (max 10)** (batch 8) — `files/routes/versions.rs`:
      `GET /api/files/{id}/versions` (`canEditFile` → 403, `current` +
      versi `createdAt DESC` tanpa limit, `canDeleteVersions` = pemilik),
      restore (POST) — pindah byte versi ke stored path baru (lokasi versi),
      byte lama → baris versi baru, hapus baris lama, `contentHash = NULL`,
      prune max 10 (`prune_old_versions`), re-index konten; kuota tak
      dihitung ulang (total byte tak berubah); hapus versi (pemilik saja,
      baris dulu baru bytes); download nama `<base>-<tanggal-UTC>.<ext>`
      (quirk `lastIndexOf(".") > 0`) + `Cache-Control: private, no-store`.
      **Penyimpangan sadar**: FE lama & Rust memanggil
      `POST .../versions/{vid}/restore` yang tak ada di repo lama (tombol
      restore lama = 404) — kedua path (`.../{vid}` dan `.../{vid}/restore`)
      dipetakan ke handler sama agar fitur berfungsi.
      Test `versions_smoke` (2 test: alur penuh + prune max 10) lulus.
- [x] **Multi storage-location (admin storage-locations)** (batch 11) —
      `lib/storage-locations.ts` + `lib/migrate-location.ts` dipetakan penuh:
      GET `{locations,mounts}` (default dulu, `fileCount` groupBy semua file
      termasuk trashed, `free` bavail, mounts `/proc/mounts` fs-nyata +
      isUserMount, `/` disembunyikan bila terpakai, urut `/` dulu);
      POST validasi 400 (absolut/direktori/writable/bukan default/belum
      terdaftar, id `loc_`+base36+6 acak); DELETE berjenjang (default →
      400, kosong → 400 pesan jumlo file/versi); PATCH `defaultEnabled`
      wajib boolean; `move` copy-verifikasi-ukuran → update baris → unlink
      → `finally` restore enabled sumber. Gate **401** semua method.
- [x] **Admin** (batch 11) — 9 route `app/api/admin/*`: users (GET/POST 201
      cek-unique-409 `Email sudah digunakan`, Math.round BigInt, PATCH
      updateData kondisional + plugin sync sebelum update, P2025 → 404
      `User tidak ditemukan`, self-delete 400), settings (**GET/PATCH**
      objek flat 6 kunci, gate 401, `String()` koersi, kosong → 400
      `No valid keys`), stats (angka number, hostStorage **bfree**,
      uptime static Instant), tokens (raw `ravaa_`+base64url 32B, prefix
      12, SHA-256, DELETE = update revokedAt → revoke ulang tetap sukses),
      plugins (manifest `./plugins/*/manifest.json` dari cwd — 4 folder
      disalin dari repo lama, AppSettings `enabledPlugins` JSON array).
      Fix deviasi: `profile.rs` bcrypt 10 → **12** (selaras `hashPassword`
      lama). FE: 5 halaman `frontend/src/pages/admin/*` + route `/admin*`
      (guard AdminOnly: belum sesi → /login, bukan admin → /drive, ala
      `app/admin/layout.tsx`) + Tools → `/drive/storage` (StorageStats).
      Test `admin_smoke` (3) + `admin_storage_smoke` (3) lulus; E2E
      Playwright 11 skenario 0 error; smoke live semua endpoint OK.
- [x] **Profile/avatar + user tokens** (batch 7) — `GET/PATCH /api/profile`
      (urutan alur password → fullName; key `null` tetap memicu alur password
      `!== undefined`; UTF-16 length; `fullName?.trim() || null`, non-string →
      500; respons PATCH select 6 kolom tanpa `isActive`/`createdAt`),
      avatar `POST/GET/DELETE /api/profile/avatar` (`<cwd>/data/avatars`,
      ext `split(".").pop() || "png"`, mime png/webp/jpeg,
      `Cache-Control: public, max-age=86400`, DELETE tanpa `data`),
      `GET /api/user/tokens` (`revokedAt IS NULL`, `lastUsedAt DESC` NULL
      terakhir) + `DELETE ?id=` (hanya milik sendiri, `id required`).
      Test `profile_smoke` (3 test) lulus; E2E Playwright lulus.
- [x] **Halaman Activity** (fix UI dilaporkan) — `frontend/src/pages/Activity.tsx`
      port dari `app/(dashboard)/activity/page.tsx` + route `/activity`
      di App.tsx (sidebar sudah menautkan `/activity` tapi route tak ada →
      selalu redirect; backend `/api/activity` sudah ada sejak batch 1).
- [x] **PWA `sw.js` + idle logout + Ctrl+K** (batch 12) — `public/sw.js`
      disalin persis (CACHE_VERSION `ravaa-drive-v4`, network-first
      navigasi + shell `/login`, SWR aset statis, API & RSC tak pernah
      di-cache, mode `?env=dev` self-destruct); `pwa-register.tsx` port
      (adaptasi teknis: `process.env.NODE_ENV` → `import.meta.env.PROD`
      Vite); `manifest.webmanifest` isi `app/manifest.ts`; `index.html`
      +meta description/theme-color/appleWebApp/icons/og/twitter ikut
      `generateMetadata`. Idle logout (`components/auth/idle-logout.tsx`)
      & Ctrl+K header sudah ada sejak batch awal. E2E Playwright PWA
      (SW aktif, cache shell, reload offline, manifest+meta) lulus 0 error.
- [x] **Share-link publik** (batch 13) — FE `frontend/src/pages/`:
      `SharedLink.tsx` (mirror `app/shared/[token]/page.tsx` 882 baris:
      kartu file/folder, breadcrumb, view single-file/note-markdown,
      form password, upload/menu buat folder-teks-office via token,
      drag-drop), `SharedPreview.tsx` (mirror `app/shared/preview/…`,
      prev/next saudara, Esc, edit teks via `TextPreview`), `Maintenance.tsx`
      (mirror `app/maintenance/page.tsx`); route `/shared/:token`,
      `/shared/preview/:token/:fileId`, `/maintenance` (tanpa sesi —
      `publicPaths` middleware lama). **Link pendek** `/s/:token`,
      `/s/:token/:fileId`, `/s/preview/:token/:fileId` dipetakan ke
      `/shared/*` — mirror `next.config.ts` rewrites (belum ada di SPA).
      **Penyimpangan sadar**: `app/shared/layout.tsx` (redirect server ke
      `/maintenance` saat `maintenance_mode`+`maintenance_block_shares`=1)
      dipindah ke backend — `shared::resolve` mengembalikan **503**
      `{"error":"Maintenance"}` (varian baru `ApiError::Maintenance`;
      kasus ini tak pernah muncul di API lama karena ditangkap layout),
      FE lalu `navigate("/maintenance")`. Test `shared_resolve_flow`
      tambah kasus 503 (termasuk token tak dikenal) + pulih 200; E2E
      Playwright 13 skenario 0 error (termasuk navigasi sub-folder,
      Escape, maintenance on/off, buka tanpa sesi, cleanup link uji).

### Fase 3 — Integrasi & cutover
- [x] **WOPI + office launcher** (batch 17) — `crates/ravaa-server/src/wopi.rs`
      (mirror `lib/wopi.ts`): token JWT HS256 per-file TTL 24 j (`exp`/`iat`),
      secret `COLLABORA_WOPI_SECRET` — production tanpa secret → verify
      selalu gagal / create 500 (hard-fail `lib/secret.ts`), dev default
      `ravaa-drive-wopi-secret-key`; `resolveWopiPermission` (owner/share
      per-user + share token publik, expired/trashed → ditolak) memakai
      `can_view_file`/`can_edit_file` yang sama dengan rute share; URL
      Collabora per-request (tunnel/LAN/fallback, regex IP/localhost lama);
      `WOPI_INTERNAL_URL` default `http://app:2713`. Rute:
      `GET/POST /api/wopi/files/{id}` (CheckFileInfo field persis —
      POST → **501** tanpa lock/rename; body hanya `{"error":…}` tanpa
      envelope `success`), `GET/contents` (stream byte + mime),
      `POST/contents` (PutFile: kuota delta bila request membawa cookie
      sesi — quirk server-to-server tanpa cookie → cek dilewati, byte lama
      jadi `FileVersion` di path sendiri, tulis in-place atomik, prune 10,
      rollback bila transaksi DB gagal). Launcher
      `GET /api/office/{fileId}` (`office.rs`, mirror halaman server
      `/office/[fileId]`): sesi **atau** `?token=` share → gate plugin
      (admin lolos) → cek format office (`isOfficeFile`) → izin →
      discovery Collabora (fetch server-side, timeout 8 dtk) → normalisasi
      origin (ssl.termination → https, koreksi ERR_SSL) → susun URL
      `access_token`+`WOPISrc`. **Penyimpangan sadar**: halaman lama
      server-component `redirect()` — di SPA endpoint baru
      `{"success":true,"data":{"url"}}` / error bercodong `code`
      (`unauthenticated`/`plugin`/`not_found`/`not_office`/`denied`/
      `not_configured`/`discovery_failed`) → FE `Office.tsx`
      (`/office/:fileId`, publicPaths lama) menavigasi/redirect persis
      cabang halaman lama. Env baru: `COLLABORA_URL(_LAN/_TUNNEL)`,
      `COLLABORA_WOPI_SECRET`, `WOPI_INTERNAL_URL` (.env.example +
      compose). Test `wopi_smoke` 1 skenario penuh (13 bab: field
      CheckFileInfo, 501, GetFile/PutFile+versi, token salah/hilang/
      fileId beda, trashed 404, share view-only ditolak tulis, launcher
      401/403/404/501, discovery palsu → URL final + roundtrip token).
      Smoke live: 401 unauthenticated, 403 plugin, 403 denied (admin bukan
      pemilik → FE `/drive`, identik halaman lama).
- [x] **Keputusan: tanpa migrasi data** (17 Des 2026) — ini aplikasi baru,
      data user lama **ditiadakan**: DB & uploads mulai bersih saat cutover.
      Migrasi *config* lama opsional — skema identik, salin per key
      `AppSettings` (INSERT/UPDATE manual bila perlu).
- [x] **Backup** (batch 14) — subcommand `ravaa-drive backup`
      (`crates/ravaa-server/src/backup.rs`): snapshot SQLite via `VACUUM INTO`
      (setara online-backup API `scripts/backup.ts` lama — aman walau server
      menulis, tanpa migrasi saat backup), salin `uploads/` rekursif, retensi
      `BACKUP_KEEP` (default 7, buang yang terlama), stamp & format folder
      identik `backup-YYYY-MM-DDTHH-MM-SS` (UTC). Env sama dengan script lama
      (`DATABASE_URL`, `UPLOAD_DIR`, `BACKUP_DIR`, `BACKUP_KEEP`) + `.env.example`
      baru. Jadwal: `deploy/ravaa-drive-backup.{service,timer}` (systemd oneshot
      harian 03:00, `Persistent=true`). Test `backup_smoke` (snapshot+salinan,
      retensi keep=3, uploads hilang → skip, DB hilang → gagal tanpa file nyasar)
      lulus; smoke live terhadap DB server berjalan → 17 file uploads tersalin,
      prune jalan, exit 0.
- [x] **Docker compose** (batch 15) — `docker-compose.home.yml` baru:
      1 container app + Collabora, **tanpa Node** (healthcheck `curl -fsS`
      ala Dockerfile, tanpa `node -e`; tanpa `NODE_ENV`/`NEXT_PUBLIC_*` —
      SPA memakai `window.location.origin`), `APP_ENV=production` +
      `MIMALLOC_PURGE_DELAY=0`, `BACKUP_DIR=/app/data/backups` di volume
      `ravaa_data`, contoh cron host: `docker exec … ravaa-drive backup`.
      Image `kholif18/ravaa-drive-rs:latest` (build di PC dev, pull di mini
      PC). `Dockerfile` divalidasi end-to-end: **build 24 langkah sukses**
      → smoke container (`/api/health` 200 & status `healthy`, `/login` 200,
      login tanpa user 401, subcommand `backup` di dalam container exit 0 —
      jalur uploads-belum-ada ikut teruji); `docker compose config` valid
      (butuh `.env` — salin `.env.example`).
- [x] **Ukur RSS idle/beban di Atom** (batch 16) — image Docker batch 15
      di-transfer ke mini PC (Atom D2700, RAM 1.958 MB), instance uji port
      2714 + bind-mount salinan konsisten DB demo & uploads (68 MB), env
      sama compose (`APP_ENV=production`, `MIMALLOC_PURGE_DELAY=0`); load
      dari PC dev via LAN; metrik `VmRSS`/`VmHWM` proses server, baseline
      **OxiCloud di mesin yang sama**:

      | Skenario | ravaa-drive (Rust) | OxiCloud |
      |---|---|---|
      | Idle awal (belum pernah load) | **19,9 MB** | 136,7 MB |
      | Beban 60 dtk (556 ops: login bcrypt, list, download, search, statis) | puncak 32,1 MB | — |
      | Generate thumbnail (12 req, 1,1 dtk — decode+resize image) | **puncak 55,3 MB** | — |
      | Burst 20 konkuren 10 dtk (376 ops) | puncak 55,3 MB, RSS 39,7 MB | — |
      | Istirahat 90 dtk (purge mimalloc) | RSS 32,2 MB | 136,7 MB |

      Kesimpulan: **puncak tertinggi 55,3 MB ≈ 40% OxiCloud, idle ≈ 15%**
      — target "≤ OxiCloud" (dan ±106 MB di README) terpenuhi jauh.
      0 error pada semua skenario. Instance uji dibersihkan dari Atom
      (container, image, file uji dihapus; service lain tak tersentuh).
- [x] **Batch 18 — tutup sisa endpoint 404 yang dipanggil FE** (audit 68
      URL API di `frontend/src` vs routes `lib.rs` — semua tercakup kecuali
      `upload-proxy`, yang **tak pernah ada** di repo lama (dicek juga di
      seluruh git history) → dibiarkan 404 identik versi lama; tombol
      attach gambar Notes tetap gagal persis seperti sebelumnya):
      - `GET/POST /api/groups` (`src/groups.rs`) — list grup keanggotaan
        user (join GroupMember, `createdAt` DESC, `members` + relasi
        `user` select `id/email/fullName` + `_count.members`); create:
        trim + potong 50 char, duplikat global → 409, pembuat jadi member
        `admin`. **Quirk**: `GroupMember` tanpa kolom `updatedAt`
        (schema Prisma) — member JSON ikut tanpa itu.
      - `POST /api/files/upload-folder` (`files/routes/upload_folder.rs`) —
        batch folder drag (`files[]`+`paths[]`, stream ke temp ala
        `spool_to_temp`), auto-create pohon folder per segmen, `mode`
        overwrite/keep-both/skip, 409 `conflict.name` = **leaf** (beda
        dari upload single yang pakai nama mentah), delta kuota pre-pass
        (folder bisa tercihta walau batch ditolak — quirk), kuota dari
        **sesi** (`getServerAuth()` kedua → tanpa sesi/`?token=` → 404
        `"User not found"` — quirk), overwrite → FileVersion + prune 10,
        **tanpa** logActivity (route upload single mencatat), response
        `{filesCount, files}` (`file_json` = `sanitizeBigInt`).
      - `GET /api/folders/{folderId}/download` (`files/routes/folder_download.rs`)
        — zip streaming level 9 memakai `ChannelWriter`/`RxStream`
        (dipublikasikan dari `bulk_download`), akses sesi saja + izin apa
        pun (view-only BOLEH), `safeZipName`, entri = file per level lalu
        subfolder rekursif, header `filename` ASCII + `filename*`
        percent-encode ala `encodeURIComponent`, file hilang di disk →
        dilewati + warn (deviasi minor: lama menghancurkan stream).
      Test baru: `groups_smoke` (list/create/trim-50/duplikat/_count),
      `upload_folder_smoke` (11 skenario: tree auto-create, 409 leaf,
      overwrite+versi, keep-both, skip, 404 root, 403 view-only, quirk
      token-tanpa-sesi, kuota, 401), `folder_download_smoke` (401/404/403,
      zip valid + entri + isi, header, file hilang tak ikut). Smoke live:
      groups list/create/409, upload-folder ke folder baru, zip
      `Uji Zip/cat.txt` berisi `ISI`. Gate: fmt/clippy 0, **26 suite**
      lulus, tsc/build/lint 0.
- [x] **Batch 19 — light theme kompatibel penuh** (laporan user: tombol
      "New Folder" tak terlihat, tabel admin Users masih dark, settings
      terlalu cerah, banyak komponen belum kompatibel). Pola: tambah
      `useTheme` + ternary `isDark ? dark : light` mengikuti konvensi
      halaman admin (input light = `bg-white border-slate-300
      text-slate-900`, label = `text-zinc-700`, badge = `bg-X-100
      text-X-600/70`). Komponen inti `ui/modal.tsx` +
      `ui/confirm-dialog.tsx` (termasuk PromptDialog) di-rewrite
      conditional — menyinari semua modal. Lanjutan: header (New Folder,
      search overlay mobile), admin Users/Settings/Plugins, seluruh
      `drive/*` (breadcrumb, shared-badge, create-*/move-*/bulk-move
      dialog, search-dropdown, upload-modal/widget, share-dialog,
      text-preview, versions-dialog), `notes/share-note-dialog`,
      `ui/move-note-dialog`, `pages/Office` (hint COLLABORA_URL dibangun
      saat render agar `isDark` bukan dep efek), `App.tsx` Splash, page
      susak (Todos, Folder/Drive drag-drop, Profile device list, Notes
      blocked hint, SharedLink button, Dashboard skeleton, details-panel
      tag). Audit otomatis: nol file berisi kelas fixed-dark tanpa
      `useTheme`, nol cabang light berisi `text-white`. Gate: fmt/clippy
      0, 26 suite lulus, tsc/build/lint 0 (warning Notes/Todos/etc
      pre-existing).
- [x] Cutover: repo lama (`../ravaa-drive`) diarsipkan, deploy pakai repo baru ini
- [x] **Batch 20 — backend ganda SQLite/PostgreSQL (feature `postgres`)**.
      Keputusan: `default = ["sqlite"]`; `postgres` = `sqlx/postgres` +
      `deadpool-postgres` + `tokio-postgres` (ikut mengaktifkan `sqlite`
      — tool migrasi SQLite→PG `migrate.rs` & jalur backup `VACUUM INTO`
      butuh keduanya dalam build sama). Runtime branch `cfg!(feature =
      "postgres")` (bukan `sqlx::Any`) — dua cabang SQL per query.
      Aturan PG: identitas reservasi dikutip (`"File"`, `"ownerId"`),
      placeholder `$n`, **nama kolom hasil SELECT tanpa kutip** (PG fold
      ke lowercase → alias `AS "u_fullName"`), `DateTime<Utc>` decode
      kolom TIMESTAMPTZ (bukan String), bind `prisma_now()` String +
      cast `::timestamptz`, `true/false` untuk BOOLEAN (bukan `1/0`),
      `IS NOT DISTINCT FROM`, `ILIKE`, `COALESCE(...)::bigint`,
      `NULLS LAST`, `json_array_elements_text($1::json)` pengganti
      `json_each(?)`. Helper: `pg_dt_str()` (`files/serialize.rs`)
      konversi TIMESTAMPTZ → format ISO Prisma. Migrasi skema:
      `migrations_postgres/0001_init.sql` + `0002_calendar.sql`
      (kalender TEXT agar bind String aman; modul `calendar.rs` tetap
      cfg-SQLite dengan kembar `calendar_postgres.rs`). Backup PG =
      `pg_dump --no-owner --no-privileges` → `ravaa.sql` (retensi
      bersama). Bug yang ditemukan & diperbaiki saat port: 4 query bind
      String→TIMESTAMPTZ tanpa cast (ApiToken lastUsed/revoked,
      UserPlugin), `INSERT INTO "User"` hardcoded SQLite, literal
      `enabled = 1` (boolean), alias `u_fullName` tanpa kutip, decode
      String `DateTime` (groups/tokens/shared), ~20 query hardcoded `?`
      (shared.rs, storage.rs, content_index.rs, user.rs). Verifikasi:
      fmt/clippy 0 (SQLite & PG), test **83/83** (SQLite), build
      PG-only lulus, live curl (auth, files, upload/chunk/versions,
      share resolve, comments, tokens, groups, admin users+plugins,
      storage, WebDAV, backup, content index) + E2E browser Playwright
      11/11 (klik kanan, drag-drop folder, copy/download/delete).
      Belum: test suite otomatis mode PG (setup test masih SQLite),
      tool migrasi SQLite→PG diuji end-to-end.

## Konvensi
- Endpoint mempertahankan path & bentuk JSON lama agar frontend port minimal.
- Rust: `cargo fmt --check`, `cargo clippy -- -D warnings`, test per modul.
- Frontend: komponen dipindah ke `frontend/src/`, ganti `next/link`→`react-router`,
  `useRouter`→hooks router, data-fetching → `fetch()` API.
- Risiko: chunk upload, share tree-ancestor walk, quota delta di 3 jalur
  (upload/version/WOPI) — port hati-hati, tulis test.
