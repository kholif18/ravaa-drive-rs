---
name: quality-deploy
description: Quality gate, toolchain mesin ini (rust/gcc/node user-space tanpa sudo), menjalankan & mendebug server, build produksi, backup, dan deploy systemd/Docker untuk ravaa-drive. Use saat verifikasi akhir perubahan, build gagal "cc not found", server tidak start, backup, deploy, atau konfigurasi .env.
---

# Quality Gate, Build & Deploy

## 0. Toolchain mesin ini (PENTING — tanpa sudo)

Mesin dev ini **tidak punya `cargo`, `gcc`/`cc`, `node`, dan tidak ada sudo
passwordless**. Semua dipasang user-space. Bila `/tmp` habis (reboot), ulangi
resep ini.

```bash
# Rust + rustfmt + clippy
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
export PATH=$HOME/.cargo/bin:$PATH
rustup component add rustfmt clippy

# C compiler (wajib: libsqlite3-sys, mimalloc, ring butuh cc)
mkdir -p /tmp/opencode/debs /tmp/opencode/gccprefix /tmp/opencode/bin
(cd /tmp/opencode/debs && apt-get download gcc-15-x86-64-linux-gnu libgcc-15-dev gcc-15)
for f in /tmp/opencode/debs/*.deb; do dpkg -x "$f" /tmp/opencode/gccprefix; done
ln -sf x86_64-linux-gnu-gcc-15 /tmp/opencode/gccprefix/usr/bin/gcc
ln -sf x86_64-linux-gnu-gcc-15 /tmp/opencode/gccprefix/usr/bin/cc
# cc1 datang dari paket cpp-15 yang sudah terpasang di sistem — hubungkan supaya
# driver gcc menemukannya (error: cannot execute 'cc1')
ln -sf /usr/libexec/gcc/x86_64-linux-gnu/15/cc1 \
       /tmp/opencode/gccprefix/usr/libexec/gcc/x86_64-linux-gnu/15/cc1
ln -sf /tmp/opencode/gccprefix/usr/bin/gcc /tmp/opencode/bin/cc
ln -sf /tmp/opencode/gccprefix/usr/bin/gcc /tmp/opencode/bin/gcc

# Node (untuk frontend)
curl -sL -o /tmp/opencode/node.tar.xz \
  https://nodejs.org/dist/v26.15.1/node-v26.15.1-linux-x64.tar.xz
mkdir -p /tmp/opencode/node
tar -xf /tmp/opencode/node.tar.xz -C /tmp/opencode/node --strip-components=1

# → jalankan SEMUA perintah dengan:
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH   # gcc + cargo
export PATH=/tmp/opencode/node/bin:$PATH               # node + npm (tambah terakhir)
```

Versi paket bisa berubah — cek dulu: `apt-cache policy gcc-15-x86-64-linux-gnu`,
`ls /usr/libexec/gcc/x86_64-linux-gnu/`.

## 1. Quality gate (WAJIB lulus sebelum bilang selesai)

```bash
export PATH=/tmp/opencode/bin:$HOME/.cargo/bin:$PATH
cargo fmt --check                              # 0 diff
cargo clippy --all-targets -- -D warnings      # exit 0
cargo test                                     # 0 failed
cd frontend && npm run build                   # bila menyentuh frontend/
```

Warning **manifest** yang muncul saat ini (bukan kegagalan):
`unused dependency async-trait / clap / ctor` di `crates/ravaa-server/Cargo.toml`
— dibiarkan dulu, jangan dihapus tanpa konfirmasi user.

## 2. Menjalankan server

```bash
cargo run                        # debug → http://127.0.0.1:2713
# supaya PID jelas & tidak ikut terminal mati:
setsid nohup ./target/debug/ravaa-drive > /tmp/opencode/server.log 2>&1 < /dev/null &

curl -s http://127.0.0.1:2713/api/health        # {"success":true,...}
tail -f /tmp/opencode/server.log
pgrep -af ravaa-drive                            # cari PID
kill <pid>                                       # berhenti
```

Dev frontend terpisah: `cd frontend && npm run dev` (Vite :5173, proxy `/api` → :2713).

### Debug cepat
| Gejala | Penyebab / solusi |
|---|---|
| `Address already in use` (2713) | sisa proses → `pgrep -af ravaa-drive` lalu kill |
| `cc: command not found` / `cannot execute 'cc1'` | toolchain §0 belum di-set / symlink cc1 belum ada |
| Server start tapi 404 semua halaman | `frontend/dist` belum dibuild → `npm run build` |
| 401 padahal sudah login | cookie `token` tidak terkirim / `APP_ENV` produksi + secret beda |
| `JWT_SECRET … refusing to fallback` | isi `JWT_SECRET` ≥ 32 char (production) |
| DB `no such column` | skema belum termigrasi → cek `migrations/` & `migrations_postgres/` |

## 3. Konfigurasi `.env`

Salin dari `.env.example`. Kunci: `JWT_SECRET` (≥32 char di production),
`DATABASE_URL`, `UPLOAD_DIR`, `PORT`, `APP_ENV`, `STATIC_DIR`.
Catatan: `.env.example` menunjuk folder lama `…/ravaa-drive-rust/data/…` —
untuk repo ini pakai **`DATABASE_URL=file:./data/ravaa.db`** (path relatif
terhadap cwd proses).

## 4. Build produksi

```bash
cargo build --release && cd frontend && npm run build
./target/release/ravaa-drive            # jalankan
# atau:
docker build -t ravaa-drive .
```
Angka RAM di README (idle 19,9 MB) diukur dari build **release**; build debug
±45 MB.

## 5. Backup

```bash
DATABASE_URL="file:./data/ravaa.db" UPLOAD_DIR=./data/uploads \
  ./target/release/ravaa-drive backup
```
`VACUUM INTO` (aman walau server menulis) + salin uploads →
`$BACKUP_DIR/backup-<ISO UTC>/` (default `./data/backups`, retensi
`BACKUP_KEEP`, default 7). Jadwal: `deploy/ravaa-drive-backup.{service,timer}`
(jam 03:00, `Persistent=true`).

## 6. Deploy

- **systemd**: `deploy/ravaa-drive.service`, `*-backup.*`, `*-cron-trash.*`
  — salin ke `/etc/systemd/system/`, `systemctl daemon-reload && systemctl enable --now ravaa-drive`.
- **Cron trash**: `POST|GET /api/cron/trash` dengan header `x-cron-secret`
  (`CRON_SECRET` di `.env`), atau admin login.
- **Docker**: `docker-compose.home.yml` (single node), `docker-compose.postgres.yml`
  (PG untuk multi-user; `pg_smoke` memakai port 5433, db `ravaa_test`,
  **meng-DROP schema** — jangan arahkan ke produksi).
- Env RAM (mimalloc): `MIMALLOC_PURGE_DELAY=0` di-set via `Environment=`
  systemd, **bukan** lewat `.env` (dotenvy terlambat membacanya).
