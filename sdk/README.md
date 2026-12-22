# SDK Ravaa-Drive

Klien resmi API Ravaa-Drive untuk pemakai di luar SPA — ketiganya
stdlib-saja (tanpa dependensi runtime) dan mengikuti kontrak yang
sama: envelope `{success, data|error}`, error dilempar sebagai
exception/error bertipe, dan method generik untuk semua path
OpenAPI (`GET /api/docs/openapi.json`, Swagger UI di `/api/docs`).

| SDK | Lokasi | Test |
|---|---|---|
| TypeScript (browser/Node) | `frontend/src/lib/api.ts` → `RavaDriveClient` (+ helper `getJson`/`postJson`/`putJson`/`patchJson`/`deleteJson`) | `cd frontend && npm test` (`api.test.ts`) |
| Python | `sdk/python/` (`ravaa_drive`) | `cd sdk/python && python3 -m unittest discover -s tests -v` |
| Go | `sdk/go/` (package `ravaa`) | `cd sdk/go && go test ./...` |

## Autentikasi

Dua jalur, sama di semua SDK:

1. **Cookie sesi** — `login(email, password)` menyimpan cookie `token`
   (Python: cookie jar `urllib`; Go: `net/http/cookiejar`; TS di
   browser: otomatis same-origin). Respons login berbentuk
   `{success, user}` — JWT tidak ada di body (quirk API lama).
2. **Bearer** — JWT sesi atau token mobile `ravaa_…` dari
   `mobileLogin`/`mobile_login`/`MobileLogin`, diteruskan lewat
   opsi `token`.

## Contoh

Python:

```python
from ravaa_drive import RavaDriveClient

c = RavaDriveClient("http://127.0.0.1:2713")
c.login("admin@ravaa.local", "***")
print(c.me())
c.create_folder("Arsip 2026")
```

Go:

```go
c := ravaa.NewClient("http://127.0.0.1:2713", "")
c.Login(ctx, "admin@ravaa.local", "***")
env, _ := c.ListFiles(ctx, "root")
```

TypeScript (di luar browser, mis. Node):

```ts
const c = new RavaDriveClient({ baseUrl: "http://127.0.0.1:2713", token });
await c.login(email, password);
const env = await c.listFiles("root");
```

## Cakupan method

Method khusus tersedia untuk: health, login/mobile-login/me/logout,
files list/create-folder/delete/search, notes, todos + todo-lists,
contacts, vault (key-package, list files). Sisanya (calendar,
share, admin, trash, dst.) lewat method generik
(`request`/`Do`/`post`/`get`/…) — path & bentuk body mengikuti
OpenAPI server.

## Release ke registry (pasca-1.0.0)

Artefak semua SDK sudah disiapkan & terverifikasi (22 Des 2026);
unggahan aktual ke PyPI/npm menunggu kredensial pemilik paket:

- **Python (PyPI):** ✅ **TERBIT 22 Des 2026** —
  https://pypi.org/project/ravaa-drive/ (1.0.0). Rilis berikutnya:
  bump versi di `sdk/python/pyproject.toml`, `python -m build` di
  `sdk/python/`, lalu `twine upload sdk/python/dist/*` dengan token
  PyPI di env (`TWINE_USERNAME=__token__`).
- **Go:** ✅ modul teruji dibaca konsumen eksternal (replace lokal);
  publikasi = tag `sdk/go/v1.0.0` pada repo ini — pemakai:
  `go get github.com/kholif18/ravaa-drive/sdk/go@sdk/go/v1.0.0`.
  Catatan: tag modul Go bersifat immutable di proxy — rilis
  berikutnya memakai nomor baru.
- **TypeScript (npm):** ✅ **TERBIT & LIVE 22 Des 2026** —
  https://www.npmjs.com/package/ravaa-drive (`ravaa-drive@1.0.0`;
  terbit via staged publishing npm — placeholder `0.0.0-stage`
  terpromosi menjadi 1.0.0, terverifikasi `npm install` + import
  dari registry bersih). Pemakai: `npm install ravaa-drive`.
  Paket mandiri di `sdk/typescript/` (build `tsc` + 7 test
  `node --test`); rilis berikutnya bump versi lalu publish seperti
  biasa.
