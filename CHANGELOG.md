# Changelog

Semua perubahan penting Ravaa-Drive dicatat di file ini.
Format mengikuti [Keep a Changelog](https://keepachangelog.com/) dan
versi mengikuti [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Diperbaiki

- Konfigurasi Collabora untuk akses LAN HTTP langsung:
  `ssl.termination=false` (sebelumnya `true` membuat browser mencoba
  TLS ke port plain sehingga editor tidak termuat; terverifikasi
  lewat build lokal CODE 26.04 + uji browser sungguhan).

## [1.1.0] — 2026-12-22

### Ditambahkan

- **Backend penyimpanan S3-compatible** (feature `s3`, `aws-sdk-s3`):
  `STORAGE_BACKEND=s3` + `S3_BUCKET`/`S3_REGION`/`S3_ENDPOINT` (+
  kredensial opsional) mengarahkan lokasi default ke bucket
  (path-style untuk endpoint kustom seperti MinIO). Seluruh jalur byte
  (upload single/chunked, WebDAV, WOPI, thumbnail, unduhan ZIP,
  download + Range) melewati trait `StorageBackend`; file > 64 MiB
  memakai multipart upload. Terverifikasi lawan S3Mock lokal
  (`tests/s3_smoke.rs`). Lokasi storage kustom tetap disk lokal.
- **Pencarian vault client-side**: filter cari (nama/mime, multi-token)
  dan sortir tanggal/nama/ukuran atas metadata terdekripsi di memori
  tab (`lib/vault-search.ts`); server tetap zero-knowledge — kueri
  tidak pernah dikirim ke server.
- **SDK resmi**: Python di PyPI (`ravaa-drive`), TypeScript di npm
  (`ravaa-drive`), Go (tag `sdk/go/v1.0.0`) — klien API stdlib-only
  (auth cookie/Bearer, envelope `{success,data|error}`) di folder
  `sdk/`.

### Diubah

- Seluruh fetch JSON frontend bermigrasi ke helper `lib/api.ts`
  (perilaku sama; `ApiError` kini membawa body envelope mentah,
  tersedia `getJsonStrict` dan `deleteJson` ber-body), termasuk
  `RavaDriveClient` untuk pemakai di luar SPA.

### Diperbaiki

- URL gambar hasil sisipan di Notes kini path relatif (sebelumnya
  ter-hardcode ke `http://localhost:2713`, rusak di deployment lain).
- Re-select user di `PATCH /api/admin/users/{id}` kini memakai
  varian query PostgreSQL yang benar (sebelumnya query gaya SQLite
  untuk kedua backend).

### Dihapus

- `frontend/src/lib/cookie.ts` yatim (warisan Next.js, tidak terimpor
  satu file pun; logika padanannya sudah di server).

## [1.0.0] — 2026-12-21

Rilis stabil pertama. Satu binary Rust (Axum + SQLite/PostgreSQL) menyajikan
API dan SPA React — tanpa Node.js di runtime.

### Fitur utama

- **Drive lengkap**: upload (single + chunked/resume), folder, versi file
  (maks 10), trash/restore + purge terjadwal, pencarian (termasuk isi teks),
  penanda visual shared/starred, filter cepat Shared/Starred, duplikat.
- **Berbagi**: tautan publik (password, batas view, expiry), share per-user
  dan per-grup, halaman **Shared with me** dan **My Shares** (tab
  Active/Revoked, ubah izin & masa berlaku, salin link, cabut, hapus
  permanen riwayat, share ulang = share baru).
- **Produktivitas**: Notes+Notebook, Tasks, Photos, Komentar, Tag,
  Activity log, Kontak (UI + CardDAV), Kalender lokal.
- **Interoperabilitas**: WebDAV (teruji rclone + Dolphin/KIO + davfs2,
  termasuk perbaikan kompatibilitas LOCK `Lock-Token`/`lockroot`, drain
  body retry-auth, dan `Depth: 1` pada file), CalDAV (termasuk
  `EXDATE`/`RDATE` + ekspansi recurrence), CardDAV, WOPI/Collabora.
- **Google Calendar**: OAuth (refresh token, PKCE), sync dua arah —
  kalender & event terimpor, dan create/update/delete event dari UI
  kini ter-push ke Google (terverifikasi live, termasuk reminder).
- **Vault E2E (opt-in, terpisah dari Drive)**: enkripsi client-side
  WebCrypto (AES-GCM per file, kunci vault dibungkus PBKDF2 600rb
  iterasi), metadata terenkripsi, berbagi file antar-user via RSA-OAEP.
  Tanpa recovery: lupa password vault = data vault hilang permanen.
  File di luar vault tetap plaintext agar preview/search/WebDAV normal.
- **Admin & operasional**: panel admin (user, settings, storage
  locations, plugin, tokens), backup terjadwal (`ravaa-drive backup`),
  migrasi SQLite↔PostgreSQL, rate-limit login per-email **dan per-IP**
  yang bertahan antar-restart, avatar ter-resize otomatis 256×256,
  cleanup chunk upload yatim, Docker (multi-stage, non-root,
  healthcheck) + systemd units.

### Dokumentasi & kualitas

- OpenAPI 3.1 di `/api/docs` (Swagger UI) + types TypeScript hasil
  generate (`npm run gen:api`) yang dipakai helper frontend.
- Test: 121 integration/unit test backend + smoke per fitur, 14 unit
  test frontend (Vitest), 5 E2E browser (Playwright, CI job khusus),
  CI GitHub Actions (backend, backend-postgres dengan `pg_smoke`
  sungguhan, frontend, e2e). Baseline line coverage backend 69,65%
  (llvm-cov, di luar target 80% — lihat TODO).

### Diketahui / pasca-1.0.0

- Belum ada backend storage S3, SDK client penuh (wrapper TS
  menyeluruh, Python, Go), dan desktop/mobile app native —
  WebDAV/DAVx5 tetap jalur resmi client eksternal.
- Uji manual klien GUI yang tersisa: macOS Finder, Windows Explorer,
  Cyberduck (butuh mesin masing-masing); Thunderbird dibatalkan.
- Batas ukuran upload: `MAX_BODY_SIZE` default 100 GiB per request
  (bisa diubah lewat env); batas penyimpanan nyata adalah kuota
  per-user (`storageLimit`, default 5 GiB, diatur admin).
