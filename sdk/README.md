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
