# Ravaa-Drive (Rust)

Cloud file personal self-hosted — pengganti total backend Next.js/Node.js
dengan **1 binary Rust** (Axum + SQLite/PostgreSQL) + **SPA React** (Vite) yang disajikan
langsung oleh binary tersebut. Dirancang untuk mini PC bertenaga rendah
(Atom D2700, RAM 1,9 GB).

Versi stabil saat ini: **1.1.0** — lihat [CHANGELOG.md](./CHANGELOG.md).

Rencana & status migrasi: lihat [MIGRATION.md](./MIGRATION.md).

## Arsitektur

```
Browser ──► ravaa-drive (binary tunggal)
             ├── /api/*     → Axum (auth, files, share, notes, …)
             ├── /*         → SPA React statis (frontend/dist)
             └── DB + file  → SQLite (default, WAL) atau PostgreSQL;
                              byte file di data/uploads/ atau S3 (fitur `s3`)
```

- **Tanpa Node.js untuk menjalankan server** — default SQLite tanpa proses DB terpisah (PostgreSQL opsional untuk multi-user). Editor office (Collabora) berjalan sebagai proses opsional terpisah, hanya bila fitur office dipakai — terukur di Atom D2700:
  idle **19,9 MB**, puncak beban **55,3 MB** (OxiCloud di mesin sama: 136,7 MB)
- Skema DB **identik** dengan Prisma lama — namun rilis ini mulai dengan
  **data baru** (keputusan: tanpa migrasi data user lama, lihat MIGRATION.md);
  config lama bisa disalin per key `AppSettings` bila perlu
- Auth kompatibel-migrasi: cookie `token` JWT HS256 (claim `id/email/role`, 7 hari),
  token Android `ravaa_`+SHA-256, hash password bcryptjs lama ($2a$/$2b$) tetap valid

## Fitur

- **Drive**: upload (single + chunked/resume), folder, versi file (maks 10),
  trash/restore + purge terjadwal, pencarian nama & isi teks, penanda
  shared/starred + filter cepat, duplikat, komentar, tag.
- **Berbagi**: tautan publik (password, batas view, expiry), share per-user
  dan per-grup, halaman My Shares & Shared with me.
- **Produktivitas**: Notes + Notebook (Markdown), Tasks, Contacts
  (UI + CardDAV), Calendar lokal + sinkron Google dua arah, Photos.
- **Vault E2E (opt-in)**: enkripsi client-side WebCrypto (AES-GCM per file,
  kunci vault dibungkus PBKDF2), metadata terenkripsi, berbagi antar-user
  via RSA-OAEP, pencarian client-side atas metadata terdekripsi.
- **Interoperabilitas**: WebDAV, CalDAV, CardDAV, WOPI/Collabora (office),
  penyimpanan lokal atau S3-compatible (feature `s3`).
- **Sistem**: panel admin, activity log, statistik storage, backup bawaan
  (`ravaa-drive backup`), OpenAPI + Swagger UI di `/api/docs`, dan SDK
  resmi di folder `sdk/` — Python (PyPI `ravaa-drive`), TypeScript (npm
  `ravaa-drive`), Go (tag `sdk/go/v1.0.0`).

## Instalasi

Jalur binary (paling sederhana):

```bash
git clone https://github.com/kholif18/ravaa-drive-rs.git
cd ravaa-drive-rs
cp .env.example .env   # isi JWT_SECRET (>= 32 karakter): openssl rand -hex 32
cd frontend && npm ci && npm run build && cd ..
cargo build --release
./target/release/ravaa-drive   # buka http://localhost:2713
```

Jalur Docker: `docker build -t ravaa-drive .`, atau compose yang sudah
disediakan — `docker-compose.home.yml` (mini PC, termasuk service
Collabora) dan `docker-compose.postgres.yml` (PostgreSQL). Panduan
systemd, PostgreSQL, S3, dan Collabora lengkap ada di
[DEPLOYMENT.md](./DEPLOYMENT.md).

### Akun admin pertama

Tidak ada halaman registrasi (by design — akun hanya dibuat admin).
Setelah server pertama kali jalan (skema DB dibuat otomatis) dan
dihentikan, sisipkan admin lewat Python (butuh modul `bcrypt`:
`pip install bcrypt`), lalu jalankan server lagi dan login:

```bash
python3 - <<'PY'
import sqlite3, secrets, string
from datetime import datetime, timezone
import bcrypt

db = sqlite3.connect("data/ravaa.db")
uid = "c" + "".join(secrets.choice(string.ascii_lowercase + string.digits) for _ in range(24))
now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000+00:00")
pw = bcrypt.hashpw("GANTI_DENGAN_PASSWORD_KUAT".encode(), bcrypt.gensalt(rounds=12)).decode()
db.execute(
    'INSERT INTO "User" (id,email,password,"fullName",role,"storageLimit","storageUsed","isActive","createdAt","updatedAt") '
    "VALUES (?,?,?,?,?,5368709120,0,1,?,?)",
    (uid, "admin@contoh.local", pw, "Admin", "admin", now, now),
)
db.commit()
print("admin dibuat:", uid)
PY
```

Ganti email & password contoh sebelum menjalankan; `storageLimit`
bisa diubah belakangan dari panel Admin → Users.

## Pengembangan

```bash
# Server (port 2713)
cargo run

# Frontend (dev, proxy /api → :2713)
cd frontend && npm install && npm run dev

# Kualitas
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cd frontend && npm run build
```

Konfigurasi: salin `.env.example` → `.env` (wajib `JWT_SECRET` di production).

## Build produksi

```bash
docker build -t ravaa-drive .
# atau tanpa Docker:
cargo build --release && cd frontend && npm run build
```

## Backup

```bash
# Snapshot SQLite (VACUUM INTO — aman walau server menulis) + salin uploads
DATABASE_URL="file:./data/ravaa.db" UPLOAD_DIR=./data/uploads \
  ./target/release/ravaa-drive backup
```

Hasil di `BACKUP_DIR` (default `./data/backups`)/`backup-<ISO UTC>/` — format
folder identik dengan script lama; `BACKUP_KEEP` (default 7) menentukan jumlah
terbaru yang disimpan. Jadwal harian via systemd:
`deploy/ravaa-drive-backup.{service,timer}` (jam 03:00, `Persistent=true`).

## Struktur

| Path | Isi |
|---|---|
| `crates/ravaa-server/` | Server Rust (lib + bin `ravaa-drive`) |
| `crates/ravaa-server/migrations/` | SQL migrasi SQLite (idempoten, kompat Prisma) |
| `crates/ravaa-server/migrations_postgres/` | SQL migrasi PostgreSQL (padanan SQLite) |
| `frontend/` | SPA React + Vite + Tailwind 4 |
| `sdk/` | SDK resmi Python / TypeScript / Go (terbit 1.0.0) |
| `deploy/` | Unit systemd service + timer backup/cron-trash |
| `prisma/schema.prisma` | Salinan skema lama — sumber kebenaran skema |
| `data/` | Runtime: `ravaa.db`, `uploads/` (gitignored) |
