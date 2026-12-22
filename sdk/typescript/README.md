# SDK TypeScript — Ravaa-Drive

Klien API Ravaa-Drive untuk Node 18+ / TypeScript — **tanpa dependensi runtime** (fetch global). Ekstraksi mandiri dari inti request `frontend/src/lib/api.ts` yang dipakai SPA internal; kontraknya sama dengan SDK Python/Go di repo ini.

## Pakai

```ts
import { RavaDriveClient } from "ravaa-drive";

const client = new RavaDriveClient({ baseUrl: "http://127.0.0.1:2713" });
await client.login("admin@ravaa.local", "***"); // sesi via cookie (pasang fetch ber-cookie jar di Node bila perlu)
const me = await client.me();
const files = await client.listFiles("root");
await client.createFolder("Arsip 2026");
```

Alternatif Bearer (JWT sesi atau token `ravaa_…`):

```ts
const env = await client.mobileLogin(email, password, "Skrip Saya");
// env.token bisa diteruskan ke instance lain lewat opsi `token`.
```

Semua method mengembalikan envelope JSON dan melempar `ApiError` (dengan `status`, `field`, dan `body` mentah bila ada) bila `success=false`. Method generik `get/post/put/patch/delete` menjangkau semua path OpenAPI (`GET /api/docs/openapi.json`).

## Kembangkan / test

```bash
npm run build   # tsc → dist/ (memakai @types/node dari frontend/ di repo ini;
                #        di luar repo: npm i -D typescript @types/node)
npm test        # build + node --test (fetch palsu, tanpa jaringan)
```

## Publikasi

Belum diterbitkan ke npm — butuh akun/token npm pemilik paket:

```bash
npm publish --access public   # nama paket di package.json perlu
                              # disesuaikan dengan scope/akun penerbit
```
