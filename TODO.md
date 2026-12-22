# Ravaa-Drive Rust — TODO & Roadmap

**Last updated**: 22 Des 2026  
**Status**: Production-ready (feature parity with Next.js version achieved)

> Catatan 20 Des 2026: roadmap disilang ulang dengan kode. Centang yang sudah
> ada di kode ditandai; sisa pekerjaan diverifikasi masih kosong. Gate terakhir
> lulus semua: `cargo fmt --check` ✓ · `cargo clippy --all-targets -D warnings` ✓
> · `cargo test` **114 passed / 0 failed** (34 suite) · `npm run build` ✓ ·
> `cargo clippy/test --features postgres` ✓ · **CI GitHub Actions aktif**.
>
> Catatan 22 Des 2026: coverage 80%+ tercapai (terukur **80,13%** lines,
> `cargo llvm-cov --tests`) dan fixture test in-memory bersama selesai —
> lihat Phase 5 & Known Issues. Gate: `cargo test` **142 passed / 0 failed**,
> clippy bersih untuk build default DAN `--features postgres`.
> Batch coverage lanjutan hari yang sama (recent/share_link/create/
> bytes/wopi/office): total **81,58%**, gate **147 passed / 0 failed**.
> Batch 3 (webdav/path, admin/tokens, js, bulk_download, chunk):
> total **82,71%**, gate **160 passed / 0 failed**.
>
> Catatan 22 Des 2026 (lanjutan): TODO nomor 3 & 4 dilanjutkan —
> search vault client-side selesai (Phase 4), SDK TS/Python/Go selesai
> (Phase 5; sisa migrasi halaman & publikasi registry tetap terbuka).
> Gate sesi ini: `cargo fmt --check` ✓ · `cargo clippy -D warnings` ✓ ·
> `cargo test` **160 passed / 0 failed** · Vitest **35 passed** ·
> `npm run build` ✓ · SDK Python 11 test + uji live ✓ · SDK Go 10 test ✓.
>
> Catatan 22 Des 2026 (batch migrasi): fetch→helper `lib/api.ts`
> batch 2 (Recent/Starred/Trash/Photos/Drive/Duplicates) selesai;
> keputusan CalDAV-client (tetap REST API) & sisa-E2E (vault tetap
> terpisah) dicatat di Phase 2/4; Explorer tetap ditunda atas
> permintaan user. Rust tidak berubah di batch ini.
>
> Catatan 22 Des 2026 (batch 3 + SDK): migrasi fetch→helper selesai
> total (sisa hanya fetch non-JSON yang sah); artefak SDK Python/TS
> siap terbit (unggahan menunggu kredensial pemilik), Go ter-tag
> `sdk/go/v1.0.0`. Gate: Vitest **38 passed**, build ✓, Python 11 ✓,
> Go ✓, TS 7 ✓ (Rust tidak berubah di batch ini).
>
> Catatan 22 Des 2026 (tuntas): publikasi oleh pemilik akun selesai
> — PyPI live 1.0.0; npm live 1.0.0 (sempat staged lalu terpromosi).
> Sisa TODO hanya Explorer (Phase 2) yang ditunda atas permintaan user.
>
> Catatan 22 Des 2026 (dok rilis): README/instalasi/DEPLOYMENT/
> WEBDAV/.env.example diperbarui untuk 1.1.0 — akun admin pertama,
> Collabora LAN `ssl.termination=false` (compose + panduan),
> troubleshooting Explorer.

---

## 🎯 Phase 1: Foundation (DONE ✓)

- [x] Auth (login, logout, me, tokens, mobile)
- [x] Files CRUD + upload chunk + download + trash/restore
- [x] Share (CRUD, public links, group shares)
- [x] Notes, tasks, photos, thumbnails, preview
- [x] Search, recent, starred, comments, tags, duplicates
- [x] Versions (max 10), multi-storage, admin panel
- [x] Activity log, profile/avatar, WOPI office integration
- [x] Backup subcommand, cron trash purge
- [x] Docker Compose, systemd units, .opencode setup
- [x] 31 integration test suites passing (53 test, 0 failed)
- [x] Frontend Vite SPA (21 pages, 100+ components)
- [x] Light/dark theme, PWA, Ctrl+K command palette

---

## 🚀 Phase 2: Protocol Interoperability (HIGH PRIORITY)

### WebDAV Support ⭐⭐⭐⭐⭐
**Goal**: Enable native OS file manager integration (Finder, Explorer, GNOME Files, Dolphin) without custom sync client.

**Benefits**:
- Mount ravaa-drive as network drive in any OS
- Standard protocol - works with all WebDAV clients (rclone, Cyberduck, etc.)
- Eliminates need for custom desktop sync client
- Better interoperability with existing tools

**Implementation**:
- [x] Research WebDAV spec (RFC 4918) + Rust crates (dav-server, warp-dav, or custom) — custom handler di Axum (`src/webdav/`)
- [x] Design path mapping: `/webdav/` → folder tree hierarchy (`src/webdav/path.rs`, resolve segmen-per-segmen ke `Folder`/`File`)
- [x] Auth: reuse existing JWT middleware or HTTP Basic Auth for compatibility — Basic + Bearer (`src/webdav/auth.rs`)
- [x] Core methods: PROPFIND (list), GET (download), PUT (upload), DELETE, MKCOL (mkdir), MOVE, COPY (+ HEAD, OPTIONS)
- [x] Locks (optional): LOCK/UNLOCK for concurrent editing safety — token palsu (fire-and-forget, cukup utk kompatibilitas klien)
- [x] Test: `tests/webdav_smoke.rs` (21 langkah: OPTIONS → PROPFIND → MKCOL → PUT → GET → MOVE → DELETE → LOCK)

**Status 21 Des 2026 — implementasi + tes otomatis + klien nyata Linux selesai.**
- [x] **Dolphin/KDE KIO teruji penuh 21 Des 2026** (`kioclient5`, slave yang
  sama dengan GUI Dolphin): `ls` root → `cp` folder+file (MKCOL+PUT) →
  `cat` verifikasi isi → `stat` → `mv` rename → `rm` file & folder, semua
  bersih; kasus tepi spasi + unicode + folder bersarang juga lulus.
  Jendela GUI Dolphin sendiri tidak digerakkan otomatis (tidak ada alat
  screenshot di sesi ini) — operasinya identik lewat KIO slave.
  **GUI Dolphin manual dikonfirmasi user 21 Des 2026**: file
  `Tes dari Dolphin.txt` dibuat dari Dolphin GUI dan terverifikasi ada
  di Drive (21 byte, isi terbaca via API/WebDAV; PUT kosong pertama
  Dolphin tersimpan sebagai versi awal di `FileVersion`).
- [x] **davfs2 teruji 21 Des 2026**: mount via fstab (grup `davfs2`) →
  ls/stat/mkdir/tulis/timpa/rename/hapus semua jalan. Dua perbaikan
  server dari pengujian ini: (1) respons LOCK kini menyertakan
  `<D:lockroot>` + header `Lock-Token` (tanpanya davfs2 gagal tulis
  dengan EIO sebelum PUT); (2) PROPFIND `Depth: 1` pada file tidak
  lagi mengembalikan listing root (RFC 4918: Depth-1 pada file =
  Depth-0) yang merusak atribusi ukuran di davfs2. Upload davfs2
  terlihat di server dengan jeda ±10 dtk (cache davfs2 by design);
  delete langsung terpropagasi.
- [x] **Nautilus/GVfs teruji 21 Des 2026**: setelah `gvfs-backends`
      terpasang, mount `dav://` via `gio` (backend yang sama dengan
      Nautilus GUI) lulus siklus penuh — list/mkdir/copy/cat/info
      (ukuran benar)/move/remove — dan terverifikasi dari sisi server.
  - Diverifikasi ulang 22 Des 2026 di sesi ini via `gio` (backend GVfs
    yang sama dengan Nautilus): mount `dav://127.0.0.1:2713/webdav/`
    → list root → mkdir/copy/cat/info(ukuran benar)/move/remove →
    bersih; terverifikasi sukses.
- [ ] Sisa klien GUI (keputusan user 21 Des 2026: **Finder dilewati** —
      tidak ada perangkat Apple; **Cyberduck dibatalkan** — tidak
      terpakai; **Explorer disiapkan user nanti** — dikonfirmasi lagi
      22 Des 2026: Explorer nanti saja):
      Windows Explorer (butuh mesin/VM Windows, disiapkan user).
      Percobaan 22 Des 2026 dari Windows fisik di LAN yang sama:
      wizard Map Network Drive mentok di "Attempting to connect",
      prompt login lambat/berulang — server terverifikasi sehat
      untuk pola Windows (OPTIONS `DAV: 1, 2`, PROPFIND Basic
      `207`; ~1,6 dtk/request terautentikasi karena verifikasi
      bcrypt cost-12), dugaan kuat sisi klien Windows (proxy
      auto-detect/WPAD dan kebijakan BasicAuthLevel untuk HTTP).
      Dicoba lagi oleh user nanti.
  - **rclone v1.76.1 teruji penuh 20 Des 2026**: PROPFIND → MKCOL → PUT →
    GET → MOVE → DELETE semua lulus sungguhan (bukan hanya smoke test).
- [x] Document client setup guide → **`WEBDAV.md`** (URL, Basic/Bearer,
  rclone, Finder, Explorer, Cyberduck, Nautilus, davfs2, troubleshooting,
  batasan)
- [x] Fix regresi trailing slash (20 Des 2026): `/webdav/` sempat jatuh ke
      fallback SPA → PROPFIND 405; route `/webdav/` ditambahkan + test
      `webdav_trailing_slash`

**Effort**: Medium (2-3 weeks)  
**Risk**: SQLite WAL mode handles concurrent reads well, but heavy multi-user writes may hit contention (see Phase 3).

---

### Calendar & CalDAV/CardDAV ⭐⭐⭐⭐
**Goal**: Kalender lokal + sinkronisasi Google read/write + server CalDAV/CardDAV untuk GNOME, Thunderbird, iOS, DAVx5.

**Status Fase 1 — Kalender lokal (2026-12-18):**
- [x] Menu sidebar `Calendar` + route `/calendar`
- [x] Schema SQLite/PG: `Calendar`, `CalendarEvent`, `CalendarConnection`
- [x] API CRUD kalender & event + owner isolation + range query
- [x] UI month-grid, navigasi bulan, modal create event
- [x] Field sync siap pakai: `uid`, `ics`, `etag`, `remoteHref`, `syncToken`, `ctag`
- [x] Week/day view + edit/delete detail panel + reminders UI
  - **Selesai 20 Des 2026**: segmented control Bulan/Minggu/Hari; time grid
    24 jam (`components/calendar/time-grid.tsx`) dengan layout kolom event
    tumpang-tindih, baris all-day, garis jam "sekarang", klik area kosong →
    buat event pada jam itu; panel detail (klik chip) berisi lokasi, deskripsi,
    daftar pengingat + tombol Edit/Hapus; form create/edit bertambah field
    Deskripsi + chip Pengingat (Tepat waktu … 1 hari) yang tersimpan ke
    `alarms` `[{minutes, action:"DISPLAY"}]` — round-trip API terverifikasi.

**Fase 2 — Google Calendar (20 Des 2026 — mayoritas selesai via REST API):**
- [x] Google OAuth2 (offline refresh token, PKCE, scope `.../auth/calendar`) — `src/google_calendar.rs` (694 baris)
- [x] Refresh token & revocation handling (`refresh_access_token` + `google_disconnect` hapus `CalendarConnection`)
- [x] Sinkronisasi kalender & event via **Google Calendar REST API** (`calendarList` + `events`), id ter-isolasi per user
- [x] UI Connect Google + tombol **Sync Now** + status di `Calendar.tsx`
- [x] Unit test `isolated_calendar_id` / `isolated_event_id` + `GET /api/calendar/google/status` di `calendar_smoke`
- [x] **Keputusan (22 Des 2026)**: sinkron Google tetap memakai REST API
      (sudah teruji live create/update/delete); CalDAV client
      (`sync-collection` RFC 6578, `PUT/DELETE/If-Match`) **tidak dibuat
      sekarang**. Pemicu buat ulang: butuh live update mendekati
      real-time, Google men-deprecate REST API yang dipakai, atau target
      sinkronisasi menjadi server CalDAV pihak ketiga (bukan Google).
      Sisi server CalDAV/CardDAV sendiri sudah selesai (Fase 3).
- [x] Parser iCalendar/RRULE sendiri tanpa crate eksternal (recurrence + VALARM)
  - **Selesai 20 Des 2026**: parser VEVENT+VALARM sudah ada di
    `caldav/ics.rs`; ekspansi recurrence ditambah di `caldav/rrule.rs` —
    `FREQ` DAILY/WEEKLY/MONTHLY/YEARLY + `INTERVAL`/`COUNT`/`UNTIL`
    (datetime UTC & date-only) / `BYDAY` (ordinal `2TU`/`-1FR`) /
    `BYMONTHDAY` (negatif) / `BYMONTH` / `WKST`.
  - Bagian belum didukung (`EXDATE`/`RDATE`/`BYSETPOS`/`BYWEEKNO`/…) →
    `parse` menolak → event jatuh ke perilaku lama (non-berulang),
    bukan ekspansi yang salah.
  - Terpasang di filter **time-range `calendar-query`** CalDAV (RFC 4791
    mewajibkan ekspansi): event berulang match bila ada occurrence di
    rentang walau `DTSTART` di luar; `COUNT` dihitung sejak `DTSTART`.
  - Test: 14 unit (interval/byday ordinal/skip bulan pendek/29 Feb
    kabisat/UNTIL/overlap) + `caldav_recurring_time_range` (5 langkah) —
    lulus; uji manual curl: PUT `RRULE` → REPORT Feb (DTSTART di luar)
    match, Mar (kuota habis) kosong ✓.
  - `EXDATE`/`RDATE` **selesai 21 Des 2026**: parse multi-nilai di
    `ics.rs` + `overlaps_ex`/`expand_ex` di `rrule.rs` (EXDATE menang)
    + serialisasi ulang; time-range CalDAV memfilter occurrence yang
    dikecualikan. Ekspansi per-occurrence di UI web **selesai 21 Des
    2026** (backend `expand_event_values` dalam jendela from/to +
    fetch berjendela di halaman Kalender + field Berulang di form).
    Sisa: `ical-rs` bila suatu saat butuh cakupan penuh.
- [x] Uji end-to-end OAuth nyata — **selesai 21 Des 2026**:
  Client ID/Secret terisi (`configured: true` setelah fix respons settings);
  consent butuh akun masuk daftar Test users (Google Auth Platform →
  Audience) + Google Calendar API di-enable di project. Hasil live:
  connect ✓ (token tersimpan), sync ✓ (4 kalender Google, 85 event),
  push create ✓ (uid/etag diselaraskan, reminder override popup terbaca
  di Google), push update ✓ (judul berubah di Google, etag baru),
  push delete ✓ (status `cancelled` di Google, sync tidak menghidupkan
  lagi). Push recurring terverifikasi live 21 Des 2026 setelah body
  diselaraskan (Google mewajibkan field `timeZone` — kini selalu
  dikirim `UTC` dengan waktu dinormalisasi ke UTC).

**Fase 3 — CalDAV/CardDAV server:**
- [x] Implementasi CalDAV `/caldav/` (PROPFIND, REPORT, GET/PUT/DELETE .ics)
  - **Selesai 20 Des 2026**: modul `src/caldav/` (`ics.rs` parser/generator
    iCalendar ringan tanpa crate — VEVENT, TZID WIB/WITA/WIT, all-day,
    DURATION, VALARM → offset menit, fold 75 oktet; `xml.rs` generator +
    parser string; `routes.rs` dispatch).
  - Discovery `/.well-known/caldav` → 301; PROPFIND root → principal →
    calendar-home → collection → event; `MKCALENDAR`; `PUT` (create 201 /
    update 204 + ETag), `GET`/`HEAD` `.ics`, `DELETE` event & kalender.
  - `REPORT`: `calendar-query` (filter `time-range` dihitung di Rust agar
    satu jalur untuk SQLite & PostgreSQL), `sync-collection` (token =
    hash terurut `id:etag` — tanpa perubahan respons hanya berisi token;
    token tak dikenal → delta penuh), `calendar-multiget` (404 per href).
  - Isolation ketat: semua path dikunci ke `user.id` (404 untuk user lain).
  - Test: 8 unit (ics/xml) + `tests/caldav_smoke.rs` (18 langkah
    discovery → MKCALENDAR → PUT/GET → query in/out range → sync token →
    DELETE) — **lulus**.
- [x] Uji dengan klien nyata — **WebDAV via KDE KIO/Dolphin**:
  20 Des 2026 `ls` root + login KDE Wallet sukses; **21 Des 2026 siklus
  penuh lulus** (cp/cat/stat/mv/rm + nama spasi-unicode bersarang) —
  detail di bagian WebDAV Phase 2.
  (Lanjutan: Thunderbird **dibatalkan user 21 Des 2026**; DAVx5 tetap
  antre — butuh device Android.)
- [x] Implementasi CardDAV `/carddav/` + tabel `Contact` + API `/api/contacts`
  - **Selesai 20 Des 2026**: skema `Contact` (migrasi `0003_contacts.sql`
    SQLite + PostgreSQL + Prisma `Contact`; kolom terurai + `vcard` utuh
    sebagai sumber kebenaran sync) — query ganda `q::` cfg per backend.
  - API `/api/contacts` (GET list / POST create / PATCH update / DELETE):
    dummy kontak dibuat via POST; response `{success, data}`; session cookie;
    `displayName` dihitung otomatis dari nama/email bila tidak diisi.
  - Modul `src/carddav/`: `vcard.rs` (parser/generator vCard 3.0 —
    escape/fold/unfold reuse `caldav::ics`, cakup UID/FN/N/EMAIL/TEL/ORG/
    TITLE/NOTE/REV) + `routes.rs` (PROPFIND root→principal→home→buku
    virtual `contacts` per user, REPORT `addressbook-query` (filter
    `text-match` substring case-insensitive), `sync-collection`,
    `addressbook-multiget` 404, GET/PUT/DELETE `.vcf` — PUT unique-violation
    uid → overwrite baris lain agar klien tidak menggantung).
  - Discovery `/.well-known/carddav` → 301; OPTIONS `DAV: 1, 2, addressbook,
    sync-collection`; isolation `user.id` (404 untuk user lain).
  - Test: 4 unit (`vcard.rs` roundtrip/escape/fold) + `contacts_smoke.rs`
    (POST dummy → GET → PATCH → DELETE, 400 tanpa nama, 401 tanpa cookie)
    + `carddav_smoke.rs` (18 langkah discovery → PUT/GET → query text-match
    in/out → sync token → multiget → DELETE) — **lulus**; uji manual curl
    di server dev: well-known 301 → OPTIONS → PROPFIND home (buku
    `<C:addressbook/>`) → GET `.vcf` round-trip dari kontak API → REPORT
    query — **lulus**.
  - UI halaman Kontak **selesai 21 Des 2026** (`/contacts`: list, cari,
    buat/ubah/hapus via modal — sinkron dengan `/carddav/`). Sisa:
    multi-buku alamat (tabel `AddressBook`) bila dibutuhkan.

**Effort**: Medium-High (3-4 weeks)  
**Risk**: Data model design - iCal format flexible but complex, need robust parser.

---

### Office / Collabora (WOPI) — teruji end-to-end 22 Des 2026
**Status**: integrasi yang sebelumnya hanya teruji via smoke test
unit (`wopi_smoke`) kini terbukti melawan Collabora sungguhan.
- **Build lokal tanpa Docker**: paket resmi CODE-deb 26.04.7.1
  (`coolwsd` + `collaboraoffice*`) diunduh dan diekstrak user-space
  ke `~/.local/opt/collabora-root` (mesin dev tanpa Docker/sudo);
  `coolwsd-systemplate-setup` membuat systemplate; server jalan
  dalam user-namespace (`unshare -rm`, untuk jail kit) dengan
  `ssl.enable=false`, `ssl.termination=false` untuk HTTP LAN
  langsung, `net.post_allow.host`/`storage.wopi.host` terbuka untuk
  host uji. Dua symlink ala postinst dibuat manual
  (`usr/bin/browser`, `usr/bin/discovery.xml`). Peringatan
  proof-key tidak berpengaruh (host WOPI Ravaa memang tidak
  memverifikasi proof).
- **Uji protokol (simulasi persis panggilan Collabora)**:
  launch (discovery asli) → CheckFileInfo → GetFile identik byte →
  LOCK 501 by design → PUT 200 → FileVersion tercipta — **lulus**.
- **Uji browser sungguhan** (Playwright/Chrome): login UI →
  `/office/{id}` redirect ke editor → dokumen terbuka → ketik →
  Ctrl+S → PutFile tersimpan sebagai versi baru; isi hasil edit
  terverifikasi di `content.xml` unduhan. Alur Calc (xlsx)
  terverifikasi sampai launch ber-token.
- **Catatan deployment**: untuk browser di LAN/Windows, port 9980
  harus dibuka di firewall host (`ufw allow 9980/tcp`) dan
  `COLLABORA_URL_LAN` diarahkan ke IP LAN — pola ini sudah menjadi
  pola compose (`docker-compose.home.yml`) produksi.

## 🔧 Phase 3: Scalability & Multi-User

### SQLite → PostgreSQL Migration (Conditional)
**Goal**: Support 10+ concurrent users without write contention or database locks.

**Current SQLite limits** (analyzed from MIGRATION.md + config):
- WAL mode: 4 max_connections, busy_timeout 5s
- **Good for**: 1-5 users, home server, embedded devices (Atom D2700 tested)
- **Pain points**:
  - Write serialization: only 1 writer at a time (BEGIN IMMEDIATE blocks)
  - Backup complexity: VACUUM INTO while app running (works but needs coordination)
  - No horizontal scaling: single-file DB, can't distribute

**When to migrate**:
- **Trigger**: >5 concurrent users OR frequent "database locked" errors in logs
- **Metric**: Monitor `SQLITE_BUSY` errors via `tracing` logs

**PostgreSQL benefits**:
- MVCC: true concurrent reads + writes (no writer blocking readers)
- Better connection pooling (sqlx supports 10-50+ connections)
- Replication, backups via pg_dump/pg_basebackup
- JSON operators for flexible queries

**Migration path (status 20 Des 2026 — SELESAI):**
- [x] Feature flag `--features postgres` di `Cargo.toml` (`postgres = ["sqlite", …]`)
- [x] Lapisan DB ganda — **bukan `trait DatabaseBackend`**, tapi `#[cfg]` per query
      + `state::DbPool` yang memilih tipe pool (PG menang bila dua fitur aktif)
- [x] Schema port: `migrations_postgres/0001_init.sql` + `0002_calendar.sql`
- [x] Migration tool: subcommand `ravaa-drive migrate-to-postgres` (`src/migrate.rs`, row-by-row)
- [x] Config: `DATABASE_URL=postgresql://…` (tanpa `DATABASE_BACKEND`; fitur = pilihan compile)
- [x] Test: `tests/pg_smoke.rs` (E2E router penuh; **auto-skip** bila server PG mati)
- [x] Docs: panduan deploy PostgreSQL di `DEPLOYMENT.md`
      — sudah ada `docker-compose.postgres.yml` (PG di :5433, db `ravaa_test`,
      suite **meng-DROP schema** → jangan arahkan ke produksi)
- [x] Jalankan `pg_smoke` penuh lawan server PG sungguhan (20 Des 2026:
      container `ravaa-postgres` hidup, **`pg_flow` RUN tanpa SKIP** —
      27 tabel tercipta termasuk `Contact`, seed user OK)
- [x] Tool `migrate-to-postgres` diuji end-to-end (20 Des 2026) — 2 bug
      diperbaiki: (1) datetime Prisma SQLite `2026-12-19T15:23:48.902344`
      (naive, fraksi 6 digit) gagal parse → NULL melanggar NOT NULL →
      parse `%.f` fraksi variable; (2) bind tipe hard-coded nama kolom →
      baca `information_schema` PG (boolean/bigint/timestamptz/bytea) +
      `MIGRATION_ORDER` dilengkapi `Calendar`/`CalendarConnection`/
      `CalendarEvent`/`Contact`. Hasil: **26/26 tabel cocok 0 beda**

**Effort**: High (4-6 weeks)  
**Trade-off**: Loses simplicity of single-file SQLite, adds PostgreSQL dependency (more RAM, complexity)

**Decision criteria**:
- **Keep SQLite if**: Target = 1-5 users, home server, simplicity priority
- **Migrate to PostgreSQL if**: Target = 10+ users, team deployment, horizontal scaling needed

**Alternative (hybrid approach)**:
- Keep SQLite as default for single-user/embedded
- Offer PostgreSQL as opt-in backend for multi-user deployments
- Both backends coexist via abstraction layer

---

## 🔐 Phase 4: Security & Privacy

### End-to-End Encryption ⭐⭐⭐⭐
**Goal**: Zero-knowledge storage - server cannot read file contents or metadata.

**Benefits**:
- Privacy: even if server compromised, data unreadable
- Compliance: GDPR/HIPAA-friendly for sensitive data

**Trade-offs**:
- **Loss**: Server-side search, thumbnails, preview, deduplication (all need plaintext)
- **Workarounds**: Client-side indexing (like Signal), encrypted metadata search (bloom filters?)

**Implementation** (rencana awal — realisasi Fase 1 di bawah memakai
WebCrypto browser, bukan `age`/libsodium server-side):
- [x] Research: kripto pilihan jatuh ke WebCrypto (AES-GCM + PBKDF2) di browser
- [x] Key management: kunci vault acak dibungkus KEK dari password
      (PBKDF2-SHA256 600rb iterasi — peran Argon2id digantikan PBKDF2
      bawaan WebCrypto); per-file key acak dibungkus kunci vault
- [x] Metadata encryption (vault): nama/mime/ukuran file terenkripsi
      sebagai blob metadata; (nama file/folder Drive biasa tetap plaintext by design)
- [x] Upload flow: client encrypts → uploads ciphertext → server stores blob
- [x] Download flow: client fetches ciphertext → decrypts locally
- [x] Share: file-key dibungkus kunci publik RSA-OAEP penerima
- [x] UI: halaman Vault + lock/unlock + ganti password (rewrap)

**Status Fase 1 — Vault opt-in pribadi (21 Des 2026, SELESAI):**
- [x] Vault terpisah dari Drive: file dienkripsi client-side (WebCrypto
      AES-GCM per file + kunci vault dibungkus PBKDF2 password, 600rb iterasi)
- [x] Backend zero-knowledge: hanya salt/wrapped-key + metadata terenkripsi
      + blob ciphertext di disk (`uploads/vault/{userId}/{id}.bin`)
- [x] Tanpa recovery key — lupa password vault = hilang permanen (disengaja)
- [x] Halaman `/vault`: setup → unlock → enkripsi & upload → download/dekripsi
      → hapus; ganti password (rewrap); kunci hanya di memori tab
- [x] My Shares (`/drive/my-shares`, `GET /api/share?scope=mine` +
      `PATCH /api/share/{shareId}`) & Shared with me ditingkatkan
      (enrichment pemilik/izin + share grup) — pola OxiCloud
- [x] Berbagi file vault antar-user (key wrapping per penerima RSA-OAEP)
      — **selesai 21 Des 2026** (lihat Fase 1 di atas)
- [x] Preview file vault terdekripsi — **selesai 21 Des 2026**: tombol
      mata mendekripsi di browser lalu menampilkan gambar/PDF/teks
      tanpa mengunduh (dekripsi tetap hanya di browser)
- [x] Search vault client-side — **selesai 22 Des 2026**: filter cari
      (nama/mime, multi-token AND) + sortir tanggal/nama/ukuran atas
      metadata yang sudah terdekripsi di memori tab
      (`lib/vault-search.ts` + `vault-search.test.ts`, input cari dan
      empty-state hasil di halaman Vault); server tetap zero-knowledge
      (kueri tidak pernah dikirim ke server).
- [x] **Keputusan sisa E2E (22 Des 2026)**: vault tetap terpisah dari
      Drive (by design). Enkripsi file Drive reguler tidak dikerjakan
      untuk sekarang karena mematahkan preview/search/WebDAV/office
      yang butuh plaintext server-side; WebDAV untuk vault tidak
      mungkin zero-knowledge di sisi server (klien WebDAV tidak
      memegang kunci vault) — jalur resmi tetap unduh/dekripsi di
      browser + pencarian client-side di atas. Tinjau ulang hanya bila
      tujuan produk berubah (mis. menerima hilangnya fitur
      server-side itu untuk file Drive biasa).

**Effort**: Very High (6-8 weeks)  
**Risk**: Key recovery - lost password = lost data (need backup key mechanism)

**Prerequisite**: Clear user education - understand trade-offs (no server search, etc.)

---

## 📚 Phase 5: Developer Experience

### OpenAPI Documentation ⭐⭐⭐
**Goal**: Auto-generated API docs for third-party integrations.

**Implementation**:
- [x] Add `utoipa` crate (OpenAPI 3.1 annotations)
- [x] Annotate all API routes with `#[utoipa::path]` — 83 path unik, 11 tag
- [x] Generate `/api/docs/openapi.json` endpoint
- [x] Serve Swagger UI at `/api/docs` (CDN — tanpa dependensi build, build tetap offline-safe)
- [x] Test: `tests/docs_smoke.rs` — validasi semua path `lib.rs` ada di spesifikasi (guard regresi)
- [x] CI: validate OpenAPI spec on every commit — `docs_smoke` adalah bagian
      `cargo test` yang berjalan di CI job backend (selesai, terverifikasi)
- [x] Generate client SDKs: TypeScript types dari OpenAPI (**selesai 21 Des
      2026** — `frontend/src/lib/api-types.ts` via `npm run gen:api`;
      script men-strip `operationId` duplikat dari salinan spec lokal
      karena utoipa memakai nama fungsi yang bertabrakan antar-handler)
- [x] Wiring types OpenAPI ke frontend (helper `lib/api.ts` + auth memakai
      `getJson`/`postJson` bertipe dari `api-types.ts`) — **selesai 21 Des 2026**
- [x] SDK TypeScript: `RavaDriveClient` + `putJson` di `lib/api.ts`
      (**selesai 22 Des 2026**, `api.test.ts` 11 test); halaman Todos
      bermigrasi penuh dari `fetch` mentah ke helper bersama tsb
      (perilaku lama dipertahankan, termasuk deteksi plugin-blocked).
- [x] SDK Python — **selesai 22 Des 2026**: `sdk/python/` package
      `ravaa_drive` (stdlib saja; 11 unit test + uji live lawan server
      nyata: login cookie, list/buat folder, search, jalur error 401).
- [x] SDK Go — **selesai 22 Des 2026**: `sdk/go/` package `ravaa`
      (stdlib saja; 10 test `httptest` incl. cookie flow, Bearer, error).
- [x] Migrasi halaman frontend batch 2 — **selesai 22 Des 2026**:
      Recent, Starred, Trash, Photos, Drive, Duplicates bermigrasi
      penuh dari `fetch` mentah ke helper `lib/api.ts` (perilaku lama
      dipertahankan termasuk pesan error plugin-blocked; fetch
      biner/blob tetap mentah secara sah).
- [x] Migrasi fetch→helper `lib/api.ts` batch 3 (tersulit→termudah)
      — **selesai 22 Des 2026**: Notes, file-grid/file-list, Profile,
      Calendar, Folder, share/details/versions dialog, admin/*,
      Activity, StorageStats, Preview, SharedLink/SharedPreview,
      Office, layout, search-dropdown, move-dialogs, use-item-drag,
      modal create-*, idle-logout. Helper kini membawa `ApiError.body`
      + `getJsonStrict` + `deleteJson` ber-body. Tersisa hanya fetch
      sah non-JSON (blob/multipart/teks mentah, masing-masing
      terkomentar).
- [x] Penyiapan publikasi SDK — **selesai 22 Des 2026**: Python
      sdist+wheel terbangun & `twine check` PASSED (+ uji pasang
      wheel); Go teruji sebagai konsumen modul eksternal & tag
      `sdk/go/v1.0.0` diterbitkan; TypeScript diekstrak ke paket
      mandiri `sdk/typescript/` (build + 7 test + `npm pack` valid).
- [x] Publikasi PyPI oleh pemilik akun — **live 22 Des 2026**:
      `ravaa-drive` 1.0.0 di https://pypi.org/project/ravaa-drive/
      (wheel+sdist terverifikasi terpasang dari registry).
- [x] Publikasi npm oleh pemilik akun — **live 22 Des 2026**:
      `ravaa-drive` 1.0.0 di
      https://www.npmjs.com/package/ravaa-drive (terbit via staged
      publishing NPM: placeholder `0.0.0-stage` pukul 03:05 UTC lalu
      terpromosi menjadi 1.0.0 pukul 03:07 UTC — token bypass-2FA
      kini memang diarahkan npm ke staging; terverifikasi
      `npm install ravaa-drive` + import dari registry bersih).
      Selain Explorer, nomor ini tuntas.

**Catatan implementasi**:
- Modul `src/docs.rs` berisi `ApiDoc` (derive `OpenApi`) + handler docs.
- **Route baru di `lib.rs` wajib didaftarkan di `ApiDoc::paths`** — jika tidak,
  `docs_smoke` gagal dengan pesan path yang hilang.
- Skema keamanan `ravaa_session` (Bearer JWT) tersedia → tombol *Authorize* di Swagger UI.

**Effort**: Low-Medium (1-2 weeks)  
**Value**: Better DX for API consumers, easier third-party integrations

---

### Expanded Test Coverage (4,500+ tests like OxiCloud)
**Goal**: Catch regressions earlier, improve stability.

**Gaps** (current 28 integration suites):
- Frontend unit tests (components, hooks, utils)
- E2E browser tests (Playwright: login flow, upload, share, search)
- WebDAV compliance tests (litmus test suite)
- CalDAV/CardDAV compliance tests
- Performance regression tests (upload speed, search latency)
- Security tests (SQL injection, XSS, CSRF, auth bypass)

**Implementation**:
- [x] Frontend unit tests (Vitest) — **selesai 21 Des 2026**: 14 test
      (`sort`, `utils`, roundtrip `vault-crypto` incl. berbagi RSA) via
      `npm test`, jalan juga di CI job frontend
- [x] Playwright E2E browser tests — **selesai 21 Des 2026**: 5 test
      Chromium headless lawan binary release + DB terisolasi
      (`frontend/e2e/`: login, sidebar, buat folder, navigasi,
      vault full-cycle setup→upload→lock→unlock→unduh terdekripsi);
      job CI `e2e` menjalankannya
- [x] Backend: expand integration tests to cover edge cases — **selesai 21 Des
      2026**: `edge_cases_smoke` (kuota upload multipart + WebDAV PUT
      ditolak/diizinkan sesuai limit, upload konkuren & chunked konkuren utuh)
- [x] CI: run all tests on PR, fail on regression — workflow CI aktif
      untuk push/PR (backend, backend-postgres+pg_smoke, frontend build+test)
- [x] Coverage target: 80%+ line coverage — **tercapai & terukur ulang
      22 Des 2026: 80,13% lines** (`cargo llvm-cov --tests`, tanpa skip).
      Batch 22 Des 2026 (suite baru `folders_list_smoke`,
      `thumb_access_smoke`, `content_token_smoke`, `upload_edge_smoke`,
      `calendar_edge_smoke`, perluasan `backup_smoke`) menaikkan modul
      terendah: folders 30,24%→92,68%, calendar 44,51%→88,01%,
      backup 51,59%→84,08%, content 53,10%→85,27%, upload 53,87%→84,84%,
      list 50,93%→73,98% (sisa besar = cabang SQL PostgreSQL yang memang
      tak terjangkau run SQLite), thumb 80,12%→88,44% (anomaly 11,76%
      lama sudah hilang; sisa = cabang S3/fallback fir).
      Tetap rendah wajar: `google_calendar.rs` 30,59% (sisa besar butuh
      OAuth/Google nyata), `main.rs`/`migrate.rs` 0% (entrypoint/
      subcommand). Batch lanjutan 22 Des 2026 (`recent_edge_smoke`,
      `share_link_edge_smoke`, `files_create_bytes_smoke`,
      `office_wopi_edge_smoke`) → total **81,58%**; modul sasaran:
      recent 63,83%→90,43%, share_link 64,84%→83,88%,
      create 66,67%→85,71%, bytes 68,54%→87,54%,
      wopi 66,60%→83,96%, office 66,67%→92,73%.
      Batch 3 (22 Des 2026; `webdav_path_edge_smoke`,
      `admin_tokens_edge_smoke`, unit test `js.rs` + `tokens::base64url`,
      `chunk_edge_smoke`, `bulk_download_edge_smoke`) → total
      **82,71%**; modul sasaran: webdav/path 66,47%→92,81%,
      admin/tokens 67,82%→86,12%, js 68,48%→97,93%,
      bulk_download 69,61%→83,75%, chunk 71,61%→89,41%.
      Modul terendah berikutnya bila mau lanjut: `admin/plugins.rs`
      70,99%, `admin/users.rs` 71,58%, `files/routes/search.rs` 72,09%,
      `profile.rs` 72,20%, `auth/mod.rs` 75,00%, `user.rs` 75,00%,
      `todos.rs` 75,30%, `files/routes/comments.rs` 75,44%.

**Effort**: Ongoing (2-3 weeks initial setup, then continuous)

---

## 🛠️ Phase 6: Optional Enhancements

### Desktop Sync Client (LOW PRIORITY)
**Status**: Blocked by WebDAV — if WebDAV implemented, native OS clients already provide sync.

**Revisit only if**: WebDAV insufficient for specific use case (e.g., offline-first selective sync like Dropbox).

**Effort**: Very High (8-12 weeks - Rust + Tauri/egui, cross-platform testing)

---

### Mobile Apps (Android/iOS)
**Status**: DAVx5 (Android) already works for CalDAV/CardDAV. File access via WebDAV.

**Custom app needed only if**: Better UX than web + DAVx5 combo.

**Effort**: Very High (12+ weeks - Flutter or Rust + tauri-mobile)

---

### Penanda visual Shared & Starred
- [x] Badge pada file/folder yang **aktif dibagikan** di grid & list
      (**selesai 21 Des 2026**): `SharedBadge` + tooltip per jenis
      (`shareBadgeTitle`: link publik/grup/user); backend mengirim
      `shared` + `shareTypes` via satu query batch `attach_share_marks`
      di list/recent/starred/photos/search (share revoked/kedaluwarsa
      dan yang tidak melibatkan user sesi tidak ikut)
- [x] Penanda **star** yang konsisten (**selesai 21 Des 2026**):
      `StarBadge` bintang terisi di kartu grid (pojok kanan atas) dan
      baris list untuk file `isStarred` — mengikuti state optimistic
      toggle; folder memang tidak punya field star
- [x] Backend: field ringkas `shared`/`shareTypes` pada payload listing
      (satu query batch ke tabel `Share`, hindari N+1)
- [x] Aksesibilitas: ikon + `title`/`aria-label` ("Shared via public
      link" dst., "Starred"), bukan warna saja; terbaca terang/gelap
- [x] Filter cepat di header: chip "Shared" / "Starred" (**selesai 21 Des
      2026**, komponen `item-filters` via slot `customRight` Header,
      aktif di Drive & Folder; client-side atas field `shared`/`isStarred`)

---

### S3-compatible Storage Backend
**Goal**: Store files in S3/MinIO/Backblaze B2 instead of local filesystem.

**Benefits**: Scalability, durability, CDN integration

**Implementation**:
- [x] Abstract storage layer: trait `StorageBackend { put_bytes,
      put_from_path, get_bytes, get_stream, delete, copy, relocate,
      local_path }` (`files/storage_backend.rs`) dengan semua jalur byte
      termigrasi (upload/chunk/WebDAV/WOPI/thumbnail/ZIP/download) —
      **selesai 21 Des 2026**
- [x] Use `rusoto_s3` or `aws-sdk-rust` — memakai `aws-sdk-s3` (feature
      `s3`, opsional); multipart manual untuk file > 64 MiB; checksum
      `WhenRequired` untuk kompatibilitas S3-compatible — **selesai
      21 Des 2026**
- [x] Config: `STORAGE_BACKEND=s3`, `S3_BUCKET`, `S3_REGION`,
      `S3_ENDPOINT` (+ `S3_ACCESS_KEY_ID`/`S3_SECRET_ACCESS_KEY`
      opsional) dengan validasi gagal-cepat saat startup — **selesai
      21 Des 2026**
- [x] Verifikasi lawan S3-compatible lokal (S3Mock via Docker,
      `tests/s3_smoke.rs` ter-gate `RAVAA_S3_TEST_ENDPOINT`): put/get/
      stream+Range/copy/relocate/delete, multipart 70 MiB, dan jalur
      HTTP WebDAV PUT/GET/Range/DELETE — **lulus 21 Des 2026**
  - Batasan yang disadari: hanya lokasi **default** yang ke bucket
    (lokasi kustom terdaftar tetap disk); blob vault, subcommand
    `backup` (menyalin pohon `uploads/`), dan relokasi antar-lokasi
    admin tetap berbasis disk lokal.

**Effort**: Medium (2-3 weeks)  
**Value**: Medium (useful for cloud deployments, overkill for home server)

---

## 📊 Prioritization Matrix

| Feature | Impact | Effort | Priority | Target Users |
|---------|--------|--------|----------|--------------|
| WebDAV | ⭐⭐⭐⭐⭐ | Medium | **HIGH** | All users |
| CalDAV/CardDAV | ⭐⭐⭐⭐ | Medium-High | **HIGH** | PIM users |
| PostgreSQL | ⭐⭐⭐ | High | **MEDIUM** | 10+ users |
| E2E Encryption | ⭐⭐⭐⭐ | Very High | **MEDIUM** | Privacy-focused |
| OpenAPI Docs | ⭐⭐⭐ | Low-Medium | **MEDIUM** | Developers |
| Expanded Tests | ⭐⭐⭐ | High | **LOW** | Stability (internal) |
| Desktop Client | ⭐⭐ | Very High | **LOW** | (wait for WebDAV) |
| Mobile Apps | ⭐⭐ | Very High | **LOW** | (DAVx5 covers it) |

---

## 🎯 Recommended Next Steps

**Short-term (Q1 2027)**:
1. [x] Implement WebDAV support (unlock native OS integration)
2. [x] Add OpenAPI documentation (better DX)
3. Monitor SQLite performance metrics in production

**Mid-term (Q2 2027)**:
4. Implement CalDAV/CardDAV (complete PIM suite)
5. Expand test coverage (frontend + E2E)

**Long-term (Q3-Q4 2027)**:
6. Evaluate PostgreSQL migration based on user count + metrics
7. Prototype E2E encryption (opt-in feature flag)

---

## 📝 Notes

**OxiCloud comparison** (analyzed 18 Des 2026):
- OxiCloud strengths: WebDAV/CalDAV/CardDAV (standard protocols), PostgreSQL, 4,500+ tests, OIDC
- Ravaa-Drive strengths: SQLite simplicity, lower RSS (20 MB idle vs 136 MB), Collabora native, photos/notes/tasks built-in
- Use case split: OxiCloud = teams/enterprise, Ravaa = embedded/home server (Atom D2700 tested)

**SQLite vs PostgreSQL decision**:
- Current SQLite setup works well for 1-5 users (WAL mode tested on Atom D2700)
- Migrate only if production metrics show write contention
- Keep both backends as options via feature flag

**WebDAV priority rationale**:
- Highest ROI: unlocks entire ecosystem of existing clients
- Lower complexity than custom sync client
- Standard protocol = better longevity

---

## 🐛 Known Issues / Tech Debt

*Status diverifikasi 20 Des 2026 (build + kode dicek langsung).*

- [x] ~~Frontend warnings: ineffective dynamic imports~~ → **selesai 21 Des
  2026**: `ShareDialog`/`BulkMoveDialog` kini diimpor statis di
  `file-grid`/`file-list` (halaman-halaman memang sudah statis, jadi
  lazy() tidak pernah memisahkan chunk). `npm run build` bebas warning
  `INEFFECTIVE_DYNAMIC_IMPORT`; `MoveDialog` tetap lazy (efektif).
- [x] ~~SQLite `:memory:` in tests: each test suite spawns new DB (slow)~~
  → **selesai 22 Des 2026**: `db::sqlite::connect_in_memory[_named]`
  (URI `mode=memory&cache=shared` — satu DB bersama antar-koneksi pool,
  nama unik per panggilan agar test paralel terisolasi; `connect(path)`
  dialihkan ke sana untuk path `:memory:`) + fixture bersama
  `ravaa_server::test_support::TestFixture` (pool in-memory, config
  factory, seed user, login, `reset()` = truncate semua tabel aplikasi
  dalam satu transaksi). Semua suite `*_smoke` dimigrasi (47 titik
  `db_path` file-temp → `:memory:`, cleanup `-wal`/`-shm` dihapus).
  Pengecualian by design: `backup_smoke` (butuh file DB nyata untuk
  `VACUUM INTO`) dan `pg_smoke` (PostgreSQL).
- [x] ~~Rate limit login per-IP & persistensi~~ → **selesai 21 Des 2026**:
  lockout per-email + per-IP (ambang IP 4× ambang email, min. 20, dari
  header forwarded; login web + mobile-login), dan state kini
  **dipersistensikan** sebagai snapshot JSON di `AppSettings`
  (`login_lockouts`: disimpan setelah record/reset, dimuat saat start —
  terkunci tidak lagi lepas hanya karena proses restart)
- [x] ~~Upload chunk cleanup~~ → **selesai 21 Des 2026**: cron
  `/api/cron/trash` kini juga menghapus `.chunks/*.part` lebih tua dari
  24 jam (`cleanup_old_chunks`, respons `data.chunksCleaned`; best-effort)
- [x] ~~Avatar image not resized~~ → **selesai 21 Des 2026**: upload avatar
  didecode + di-resize maks 256×256 → PNG via crate `image`
  (`resize_avatar`); yang tidak bisa didecode (SVG/lama) disimpan apa
  adanya; file avatar lama user dibersihkan sebelum tulis
- [x] ~~**Baru**: 3 dependensi tak terpakai~~ → **dibereskan 20 Des 2026**:
  `async-trait` & `ctor` dihapus (tidak dipakai — `db/backend.rs` ternyata
  file mati/tidak dimodulkan); `deadpool-postgres` & `tokio-postgres` juga
  dihapus (diaktifkan feature `postgres` tapi tidak dipakai kode — sqlx
  membawa driver sendiri). **`clap` dipertahankan** tapi kini
  `optional` khusus feature `postgres` (dipakai `src/migrate.rs`) —
  build default tidak lagi menariknya / tanpa warning unused.
- [x] ~~**Baru**: belum ada CI~~ → **selesai 20 Des 2026**: `.github/workflows/ci.yml`
  dengan 3 job — `backend` (fmt + clippy `-D warnings` + test), `backend-postgres`
  (clippy & test `--features postgres`; `pg_smoke` auto-skip tanpa server PG),
  `frontend` (npm ci + build). Trigger: push `main`, PR, `workflow_dispatch`.
  - Service PostgreSQL sungguhan **ditambahkan 21 Des 2026** ke job
    `backend-postgres` (`postgres:16-alpine`, port 5433,
    `ravaa:ravaa123/ravaa_test` = default `pg_smoke`) sehingga
    `pg_smoke` jalan penuh di CI, bukan lagi auto-skip

---

## 🔗 References

- OxiCloud repo: https://github.com/AtalayaLabs/OxiCloud (MIT license, 3.8k ⭐)
- WebDAV spec: RFC 4918
- CalDAV spec: RFC 4791
- CardDAV spec: RFC 6352
- Current deployment: DEPLOYMENT.md, deploy/*.service
- Migration log: MIGRATION.md (all 36 checkboxes done ✓)
