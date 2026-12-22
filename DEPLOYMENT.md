# Ravaa-Drive Rust — Deployment Guide

## Production Setup (Systemd + Binary)

### Prerequisites

- Linux server (Debian/Ubuntu recommended)
- systemd (default on modern distros)
- curl (for cron job)
- ~200 MB disk (binary + schema)

### Installation

1. **Build release binary** (di mesin dev):
```bash
cd <folder-repo-ravaa-drive-rs>
cargo build -p ravaa-server --release
# Output: target/release/ravaa-drive (~50 MB)
```

2. **Copy ke server:**
```bash
scp target/release/ravaa-drive user@server:/opt/ravaa-drive/
chmod +x /opt/ravaa-drive/ravaa-drive
```

   Frontend (SPA) ikut disalin — unit systemd bekerja dari
   `/opt/ravaa-drive` sehingga `dist` harus di `frontend/dist` di sana:

   ```bash
   # di mesin dev, setelah build frontend:
   scp -r frontend/dist user@server:/opt/ravaa-drive/frontend/dist
   ```

4. **Setup data directory:**
```bash
sudo mkdir -p /opt/ravaa-drive/data/{uploads,backups}
sudo chown -R ravaa:ravaa /opt/ravaa-drive/
sudo chmod 700 /opt/ravaa-drive/data
```

5. **Create systemd user & group:**
```bash
sudo useradd -r -s /bin/false -d /opt/ravaa-drive ravaa
```

6. **Copy config template:**
```bash
cp .env.example /opt/ravaa-drive/.env
# Edit /opt/ravaa-drive/.env — isi JWT_SECRET, CRON_SECRET, dsb.
# Contoh:
#   JWT_SECRET=<openssl rand -hex 32>
#   DATABASE_URL=file:/opt/ravaa-drive/data/ravaa.db
#   UPLOAD_DIR=/opt/ravaa-drive/data/uploads
#   TRASH_RETENTION_DAYS=30
#   CRON_SECRET=<openssl rand -hex 32>
#   COLLABORA_WOPI_SECRET=<openssl rand -hex 32>  # jika pakai office
```

7. **Install systemd units:**
```bash
sudo cp deploy/ravaa-drive.service /etc/systemd/system/
sudo cp deploy/ravaa-drive-backup.service deploy/ravaa-drive-backup.timer /etc/systemd/system/
sudo cp deploy/ravaa-drive-cron-trash.service deploy/ravaa-drive-cron-trash.timer /etc/systemd/system/
sudo systemctl daemon-reload
```

### Start Services

```bash
# API server (auto-start on boot)
sudo systemctl enable --now ravaa-drive

# Backup timer (daily 03:00)
sudo systemctl enable --now ravaa-drive-backup.timer

# Trash auto-purge timer (daily 02:00)
sudo systemctl enable --now ravaa-drive-cron-trash.timer

# Check status
sudo systemctl status ravaa-drive
sudo systemctl list-timers
```

### Verification

```bash
# Health check
curl http://localhost:2713/api/health

# Logs
sudo journalctl -u ravaa-drive -f

# Cron trash manual test
curl -H "x-cron-secret: $(grep CRON_SECRET /opt/ravaa-drive/.env | cut -d= -f2)" \
  http://localhost:2713/api/cron/trash
```

### Buat akun admin pertama

Tidak ada endpoint/halaman registrasi (by design — akun hanya dibuat
admin). Setelah service pertama kali start (skema DB terbuat otomatis),
hentikan, sisipkan admin, lalu start lagi:

```bash
sudo systemctl stop ravaa-drive
python3 - <<'PY'
import sqlite3, secrets, string
from datetime import datetime, timezone
import bcrypt

db = sqlite3.connect("/opt/ravaa-drive/data/ravaa.db")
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
sudo systemctl start ravaa-drive
```

Butuh modul Python `bcrypt` (`pip install bcrypt` bila belum ada).
Ganti email/password contoh sebelum menjalankan; verifikasi dengan
login lewat browser di `http://<ip-server>:2713`. Akun berikutnya
dibuat dari panel **Admin → Users**.

---

## Docker Deployment (Mini PC)

### Build image (dev machine only)

```bash
cd <folder-repo-ravaa-drive-rs>
docker build -t kholif18/ravaa-drive-rs:latest .
docker push kholif18/ravaa-drive-rs:latest
```

### Deploy on mini PC

1. **Copy docker-compose + .env:**
```bash
scp docker-compose.home.yml .env mini-pc:/opt/ravaa-drive/
cd /opt/ravaa-drive
docker compose -f docker-compose.home.yml up -d
```

2. **Verify:**
```bash
docker ps
docker logs ravaa-drive-app-1
```

3. **Cron backup via host cron:**
```bash
# /etc/cron.d/ravaa-backup
0 2 * * * docker exec ravaa-drive-app-1 ravaa-drive backup >> /var/log/ravaa-backup.log 2>&1
```

---

## Office (Collabora) — Opsional

Editor office berjalan di proses Collabora CODE terpisah; Ravaa
menjadi WOPI host. Terverifikasi end-to-end (discovery asli,
CheckFileInfo/GetFile, PutFile + versi, sesi browser sungguhan)
pada 22 Des 2026.

- **Docker**: service `collabora` di `docker-compose.home.yml`
  sudah siap (port 9980). Untuk deployment binary/systemd,
  jalankan image `collabora/code` (atau paket CODE-deb) di host
  yang sama dengan parameter setara compose.
- **Penting — `ssl.termination`**: untuk akses HTTP LAN langsung
  pakai `--o:ssl.enable=false --o:ssl.termination=false`.
  `termination=true` hanya bila Collabora diletakkan di balik
  reverse proxy HTTPS. Dengan `true` pada HTTP polos, discovery
  mengiklankan URL https dan browser mencoba TLS ke port plain
  sehingga editor tidak pernah termuat.
- **Env sisi Ravaa**: `COLLABORA_URL_LAN` (browser LAN/localhost),
  `COLLABORA_URL_TUNNEL` (browser via domain HTTPS, deteksi lewat
  `APP_URL`), fallback `COLLABORA_URL`, `COLLABORA_INTERNAL_URL`
  (fetch discovery server-side — set ke alamat langsung antar
  container, mis. `http://collabora:9980`, bila URL publik tunnel
  tak terjangkau balik dari LAN/hairpin NAT), `WOPI_INTERNAL_URL`
  (URL Ravaa yang dapat dijangkau proses Collabora), dan
  `COLLABORA_WOPI_SECRET` (≥32 karakter, wajib).
- Port **9980** harus terbuka dari browser (firewall host).

Cek cepat: `curl -s {COLLABORA_URL_LAN}/hosting/discovery` harus
membalas `200` dengan dokumen `<wopi-discovery>`.

---

## Migration dari Next.js (Opsional)

### Data kompatibel (schema identik):

```bash
# SQLite lama bisa langsung pakai (Prisma schema = Rust SQLx schema)
cp /old/data/ravaa.db /opt/ravaa-drive/data/

# Update JSON share token jika ada (struktur sama)
# No transformation needed
```

### Aplikasi lama bisa tetap hidup (berbeda port):

```bash
# Next.js: port 2713 (old)
# Rust: port 2714 (staging test) atau beda domain
# Setelah verify, switch domain ke Rust binary
```

---

## PostgreSQL Deployment (Opsional)

Untuk 10+ user concurrent tanpa write contention (fitur `postgres`).
SQLite tetap default — build tanpa `--features postgres` = perilaku lama.

### 1. Jalankan PostgreSQL

```bash
# Docker (port 5433, credential di docker-compose.postgres.yml)
docker compose -f docker-compose.postgres.yml up -d postgres

# Verifikasi
docker exec ravaa-postgres pg_isready -U ravaa -d ravaa
```

Skema **dibuat otomatis** saat server start (`migrations_postgres/`
dijalankan via `sqlx::migrate`) — tidak perlu migrate manual.

### 2. Migrasi data SQLite → PostgreSQL (sekali jalan)

```bash
# Build dengan fitur postgres
cargo build --release --features postgres

# Pindahkan data (row-by-row; ON CONFLICT DO NOTHING = aman diulang)
./target/release/ravaa-drive migrate-to-postgres \
  --sqlite-path /opt/ravaa-drive/data/ravaa.db \
  --postgres-url "postgresql://user:password@localhost:5433/ravaa"

# Verifikasi: bandingkan jumlah baris per tabel
```

- Tabel ikut `MIGRATION_ORDER` di `src/migrate.rs` (urut dependency —
  **tabel baru wajib ditambahkan ke daftar itu**).
- Tipe nilai bind mengikuti `information_schema` PostgreSQL
  (boolean/bigint/timestamptz/bytea/text) — bukan daftar nama kolom.
- Setelah data cocok, backup SQLite lama jangan dihapus dulu.

### 3. Jalankan server dengan PostgreSQL

```bash
# .env
DATABASE_URL=postgresql://user:password@localhost:5433/ravaa
# (build harus --features postgres; bila kedua fitur aktif, PostgreSQL
#  diprioritaskan)

cargo run --features postgres   # atau systemd unit yang sudah di-update
```

### 4. Backup

```bash
# PG: gunakan pg_dump (bukan tool `backup` SQLite)
docker exec ravaa-postgres pg_dump -U ravaa ravaa > /opt/ravaa-drive/data/backups/ravaa-$(date +%F).sql

# Upload tetap di UPLOAD_DIR — backup terpisah seperti biasa
```

### 5. Uji regresi PG

```bash
# pg_smoke auto-skip bila server tak terjangkau; sediakan db test dulu:
#   CREATE DATABASE ravaa_test;
PG_TEST_URL=postgresql://ravaa:ravaa123@localhost:5433/ravaa_test \
  cargo test --features postgres --test pg_smoke
```

---

## Maintenance

### Manual backup anytime

```bash
ravaa-drive backup
# Buat SQLite snapshot + copy uploads ke BACKUP_DIR
# Default: /opt/ravaa-drive/data/backups/ (keep 7 hari)
```

### Manual trash purge

```bash
# Via admin UI: Settings → Storage → Clean trash
# Via API: POST /api/cron/trash (admin auth)
# Via curl: curl -H "x-cron-secret: SECRET" http://localhost:2713/api/cron/trash
```

### View logs

```bash
sudo journalctl -u ravaa-drive -n 100
sudo journalctl -u ravaa-drive-backup.service -n 50
```

### Restart service

```bash
sudo systemctl restart ravaa-drive
# Frontend hotswap via vite rebuild + docker compose restart (jika docker)
```

---

## Troubleshooting

### Service won't start

```bash
sudo journalctl -u ravaa-drive -n 20
# Check: JWT_SECRET, DATABASE_URL, UPLOAD_DIR perms
```

### Cron trash not running

```bash
sudo systemctl status ravaa-drive-cron-trash.timer
sudo systemctl list-timers ravaa-drive-cron-trash.timer
# Check: CRON_SECRET in .env, curl reachable
```

### Storage disk space warning

```bash
# Check uploads
du -sh /opt/ravaa-drive/data/uploads

# Cleanup old backups manually
rm -f /opt/ravaa-drive/data/backups/ravaa-*.db.bak.* # keep latest 7
```

### Collabora office not working

```bash
# Check env vars set:
grep COLLABORA /opt/ravaa-drive/.env
grep WOPI_INTERNAL_URL /opt/ravaa-drive/.env
# COLLABORA_WOPI_SECRET must be 32+ char
# {COLLABORA_URL_LAN}/hosting/discovery harus membalas 200:
curl -s http://<ip-host>:9980/hosting/discovery | head -c 200
```

- Editor tidak pernah termuat / browser mencoba TLS ke port 9980:
  `ssl.termination` masih `true` padahal akses HTTP LAN langsung —
  set `false` (lihat seksi Office).
- Dokumen gagal dibuka walau editor tampil: `WOPI_INTERNAL_URL`
  tidak terjangkau dari proses Collabora (uji
  `curl {WOPI_INTERNAL_URL}/api/health` dari host/container
  Collabora).
- Editor tidak terjangkau dari browser LAN: port 9980 tertutup
  firewall (`sudo ufw allow 9980/tcp`).

---

## Performance Tuning

### Measured (Atom D2700, 2GB RAM)

- Idle RSS: 19.9 MB (vs OxiCloud 136.7 MB)
- Peak RSS (upload): 55.3 MB
- Chunk upload (500 MB): ~2 sec

### Optimize

```bash
# Reduce MIMALLOC_PURGE_DELAY (default 0 di production — OK)
# systemd EnvironmentFile:
Environment=MIMALLOC_PURGE_DELAY=0

# SQLite WAL mode (default) — OK untuk small writes, bagus untuk backup
# SQLite page cache (default 4 MB) — OK untuk embedded

# Frontend static gzip (nginx jika pakai reverse proxy)
# API caching: none (write-heavy, share token validated per req)
```

---

## Upgrade

```bash
# 1. Backup
sudo systemctl stop ravaa-drive
cp -r /opt/ravaa-drive/data{,.backup-$(date +%s)}

# 2. Build & deploy new binary
cargo build -p ravaa-server --release
scp target/release/ravaa-drive user@server:/opt/ravaa-drive/

# 3. Start
sudo systemctl start ravaa-drive
curl http://localhost:2713/api/health

# 4. Verify (25-30 sec warmup untuk SQLx compile-time checks)
```

---

## Disaster Recovery

```bash
# Restore from backup
sudo systemctl stop ravaa-drive
rm /opt/ravaa-drive/data/ravaa.db*
cp /opt/ravaa-drive/data/backups/ravaa-20261217.db.bak /opt/ravaa-drive/data/ravaa.db
sudo systemctl start ravaa-drive
```
