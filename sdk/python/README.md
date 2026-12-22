# SDK Python — Ravaa-Drive

Klien API Ravaa-Drive memakai **stdlib saja** (`urllib`) — tanpa dependensi.

## Pakai

```python
from ravaa_drive import RavaDriveClient, RavaDriveError

client = RavaDriveClient("http://127.0.0.1:2713")
client.login("admin@ravaa.local", "****")   # sesi via cookie jar internal
me = client.me()
files = client.list_files("root")
client.create_folder("Arsip 2026")
items = client.search("laporan")
```

Alternatif Bearer (JWT sesi atau token mobile `ravaa_…`):

```python
client = RavaDriveClient("http://127.0.0.1:2713", token="ravaa_…")
env = client.mobile_login(email, password, device_name="Skrip Saya")
```

Semua method mengembalikan envelope JSON (`{"success": true, "data": ...}`;
khusus login: `{"success": true, "user": {...}}`) dan melempar
`RavaDriveError(status, message, field)` bila `success=false`.
Untuk path yang belum punya method khusus, pakai pintu generik:

```python
client.request("GET", "/api/calendar-events")
client.request("POST", "/api/contacts", {"displayName": "Budi", "email": "b@x.y"})
```

Daftar lengkap path ada di OpenAPI server: `GET /api/docs/openapi.json`
(Swagger UI di `/api/docs`).

## Test

```bash
cd sdk/python && python3 -m unittest discover -s tests -v
```

## Pasang lokal (opsional)

```bash
pip install ./sdk/python   # pyproject.toml; tanpa dependensi runtime
```
