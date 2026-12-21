// Generate tipe TypeScript dari OpenAPI server yang sedang jalan.
//
// Kenapa `operationId` dibuang dari salinan lokal: utoipa memakai nama
// fungsi Rust sebagai operationId, dan banyak handler berbagi nama
// (`list`, `create`, `get`, …) — openapi-typescript memakai operationId
// sebagai nama properti, sehingga generate bentrok (duplicate
// identifier). Tanpa operationId generator memakai kata kerja HTTP
// (get/post/…) yang unik per path. Spec di server tidak diubah.
//
// Prasyarat: server jalan di API_URL (default http://127.0.0.1:2713).
// Generator dijalankan via npx dengan typescript@5 terisolasi karena
// openapi-typescript belum kompatibel dengan API printer TypeScript 7.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const apiUrl =
  process.env.API_URL ?? "http://127.0.0.1:2713/api/docs/openapi.json";
const frontendDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const res = await fetch(apiUrl);
if (!res.ok) throw new Error(`GET ${apiUrl} → HTTP ${res.status} (server jalan?)`);
const spec = await res.json();

for (const operations of Object.values(spec.paths ?? {})) {
  for (const operation of Object.values(operations)) {
    if (operation && typeof operation === "object") delete operation.operationId;
  }
}

const tmpSpec = path.join(tmpdir(), "ravaa-openapi.json");
writeFileSync(tmpSpec, JSON.stringify(spec));

execFileSync(
  "npx",
  [
    "-y",
    "-p",
    "openapi-typescript@7",
    "-p",
    "typescript@5",
    "openapi-typescript",
    tmpSpec,
    "-o",
    path.join(frontendDir, "src/lib/api-types.ts"),
  ],
  { cwd: frontendDir, stdio: "inherit" }
);
