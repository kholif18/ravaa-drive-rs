# Ravaa-Drive (Rust)

Cloud file personal self-hosted — pengganti total backend Next.js/Node.js
dengan **1 binary Rust** (Axum + SQLite) + **SPA React** (Vite) yang disajikan
langsung oleh binary tersebut. Dirancang untuk mini PC bertenaga rendah
(Atom D2700, RAM 1,9 GB).

Versi stabil saat ini: **1.0.0** — lihat [CHANGELOG.md](./CHANGELOG.md).

Rencana & status migrasi: lihat [MIGRATION.md](./MIGRATION.md).
Kode Next.js lama (referensi porting): `/home/seira/Projects/ravaa-drive`.

## Arsitektur

```
Browser ──► ravaa-drive (binary tunggal)
             ├── /api/*     → Axum (auth, files, share, notes, …)
             ├── /*         → SPA React statis (frontend/dist)
             └── SQLite     → data/ravaa.db (WAL) + data/uploads/
```

- **Tanpa Node.js, tanpa proses DB terpisah** — terukur di Atom D2700:
  idle **19,9 MB**, puncak beban **55,3 MB** (OxiCloud di mesin sama: 136,7 MB)
- Skema DB **identik** dengan Prisma lama — namun rilis ini mulai dengan
  **data baru** (keputusan: tanpa migrasi data user lama, lihat MIGRATION.md);
  config lama bisa disalin per key `AppSettings` bila perlu
- Auth kompatibel-migrasi: cookie `token` JWT HS256 (claim `id/email/role`, 7 hari),
  token Android `ravaa_`+SHA-256, hash password bcryptjs lama ($2a$/$2b$) tetap valid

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
| `crates/ravaa-server/migrations/` | SQL migrasi (idempoten, kompat Prisma) |
| `frontend/` | SPA React + Vite + Tailwind 4 |
| `prisma/schema.prisma` | Salinan skema lama — sumber kebenaran skema |
| `data/` | Runtime: `ravaa.db`, `uploads/` (gitignored) |
