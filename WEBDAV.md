# Panduan WebDAV — Akses File dari Klien Eksternal

Ravaa-Drive menyediakan **server WebDAV** (RFC 4918) bawaan — tanpa proses
tambahan, tanpa dependensi eksternal. Anda bisa memakai klien WebDAV apa pun
(Finder, Windows Explorer, rclone, Cyberduck, Nautilus, davfs2) untuk
melihat, mengunggah, mengunduh, memindahkan, dan mengunci file seperti drive
lokal.

## URL dasar

```
https://domain-anda.tld/webdav/        # produksi (di balik reverse proxy)
http://127.0.0.1:2713/webdav/         # lokal / dev
```

> **Pakai trailing slash** (`/webdav/`). Tanpa slash pun berfungsi, tetapi
> hampir semua klien mengirimnya dengan slash — keduanya sudah didukung
> (ada test regresi `webdav_trailing_slash`).

## Autentikasi

Dua cara (boleh dua-duanya):

| Cara | Format | Cocok untuk |
|---|---|---|
| **HTTP Basic** | `email` + `password` akun Ravaa (bcrypt, akun harus aktif) | Finder, Explorer, Cyberduck, Nautilus, rclone, davfs2 |
| **Bearer token** | `Authorization: Bearer <token>` — JWT sesi atau token API `ravaa_…` | skrip, integrasi programatik |

Contoh curl (Basic):

```bash
curl -u email@anda.tld:password123 \
  -X PROPFIND -H "Depth: 1" https://domain.tld/webdav/
```

Contoh curl (Bearer):

```bash
curl -H "Authorization: Bearer ravaa_xxxxx" \
  -X PROPFIND -H "Depth: 1" https://domain.tld/webdav/
```

## Metode yang didukung

`OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, COPY, MOVE, LOCK, UNLOCK`

Cakupan: daftar folder (PROPFIND), buat folder (MKCOL), unggah (PUT),
unduh (GET/Range), hapus (DELETE), salin/pindah (COPY/MOVE), dan
kunci berkas (LOCK/UNLOCK — token lock kompatibel untuk klien
Office/Explorer).

## Cara menghubungkan tiap klien

### rclone (Linux/macOS/Windows — paling mudah untuk skrip)

```bash
rclone config create ravaa webdav \
  url=https://domain.tld/webdav vendor=other \
  user=email@anda.tld pass="$(rclone obscure password123)"

rclone lsd ravaa:            # daftar folder root
rclone mkdir ravaa:Proyek    # buat folder
rclone copyto ./laporan.pdf ravaa:Proyek/laporan.pdf
rclone sync ./foto ravaa:Foto --progress
rclone cat ravaa:Proyek/laporan.pdf
```

### macOS Finder

1. **Go → Connect to Server** (`⌘K`)
2. Isi `https://domain.tld/webdav/`
3. Masukkan email + password akun Ravaa
4. Server muncul di sidebar → bisa dipakai seperti drive lokal

### Windows Explorer

1. Klik kanan **This PC → Map network drive**
2. Folder: `https://domain.tld/webdav/`
3. Centang **Connect using different credentials** → email + password
4. Jika gagal karena SSL self-signed: jalankan
   `net use https://domain.tld/webdav /user:email password`
   atau tambahkan sertifikat ke trusted root (WebDAV Windows menolak
   self-signed certificate).
5. Khusus HTTP polos di LAN (tidak ada SSL): Windows menolak
   mengirim kredensial Basic lewat HTTP secara default — set
   `HKLM\SYSTEM\CurrentControlSet\Services\WebClient\Parameters\BasicAuthLevel`
   (DWORD) ke `2`, restart layanan **WebClient**, lalu mapping ulang.
   Matikan juga **proxy auto-detect** (Settings → Network & Internet →
   Proxy) — deteksi WPAD di LAN adalah penyebab umum wizard
   menggantung lama di “Attempting to connect”. Login yang lambat
   (puluhan detik) masih normal di server CPU rendah karena
   verifikasi password bcrypt per-request.
6. Alternatif bila wizard gagal: dari CMD jalankan
   `net use Z: http://<ip-server>:2713/webdav/ /user:<email> <password>`
   dan perhatikan nomor “System error” bila gagal (67 = path tidak
   ketemu, 86/1326 = kredensial ditolak). Pastikan layanan
   **WebClient** berstatus Running di `services.msc`.

### Cyberduck / Mountain Duck

1. **Open Connection → WebDAV**
2. Server: `domain.tld`, port `443`, centang **Use SSL**
3. Email + password

### GNOME Files (Nautilus) / gvfs

1. **Other Locations → Connect to Server**
2. `davs://domain.tld/webdav/`

### davfs2 (mount sebagai folder lokal, Linux)

```bash
sudo apt install davfs2
mkdir -p ~/ravaa
# /etc/davfs2/secrets — baris:
# https://domain.tld/webdav/  email@anda.tld  password123
sudo mount -t davfs https://domain.tld/webdav/ ~/ravaa
```

## Troubleshooting

| Gejala | Penyebab / solusi |
|---|---|
| `401` + `WWW-Authenticate: Basic` | Kredensial salah, atau akun `isActive = false` |
| `405 Method Not Allowed` (`Allow: GET, HEAD`) | Path di luar `/webdav/` — pastikan URL benar dan diakhiri `/` |
| `404` pada folder yang jelas ada | Path case-sensitive dan mengikuti tree folder Ravaa (folder dibuat via WebDAV memang muncul di aplikasi web) |
| Windows: "server tidak mendukung SSL" / error cert | Self-signed certificate — pakai sertifikat valid (Let's Encrypt) atau import CA ke Windows |
| Finder: "server tidak mengizinkan koneksi" | Coba `http://` lokal dulu untuk memastikan; untuk produksi wajib HTTPS + Basic auth aktif |
| Perubahan dari aplikasi web tidak muncul di klien | Klik refresh/reconnect — WebDAV tidak mendorong perubahan (tanpa polling) |

## Batasan yang diketahui

- **Tanpa CalDAV/CardDAV** — kalender/kontak lewat API Ravaa / Google
  Calendar (lihat `TODO.md`, bagian Calendar).
- Lock bersifat **kompatibilitas klien** (token lock dipalsukan agar
  Explorer/Office senang) — bukan lock sinkron antar-klien.
- Versi file, trash, share tetap berlaku: file yang dihapus via WebDAV masuk
  trash (soft delete), versi tersimpan seperti biasa.

## Verifikasi cepat setelah setup

```bash
# 1. Autentikasi + daftar root (harus 207 Multi-Status)
curl -s -u email:pass -X PROPFIND -H "Depth: 1" https://domain.tld/webdav/ | head -c 300

# 2. Buat folder + unggah + unduh ulang
curl -s -u email:pass -X MKCOL https://domain.tld/webdav/uji/
curl -s -u email:pass -T catatan.txt https://domain.tld/webdav/uji/catatan.txt
curl -s -u email:pass https://domain.tld/webdav/uji/catatan.txt
```

Test otomatis server: `cargo test --test webdav_smoke`
(mencakup OPTIONS → PROPFIND → MKCOL → PUT → GET → COPY → MOVE → LOCK →
DELETE + regresi trailing slash).
