// Test SDK TypeScript — fetch palsu yang diinjeksi, tanpa jaringan.
// Jalankan: npm test (build dulu, lalu node --test).

import { test } from "node:test";
import assert from "node:assert/strict";
import { ApiError, RavaDriveClient } from "../dist/index.js";

function fakeFetch(handler) {
  const calls = [];
  const fn = async (input, init = {}) => {
    const call = { url: String(input), init };
    calls.push(call);
    return handler(call);
  };
  fn.calls = calls;
  return fn;
}

const resp = (status, body) => ({
  ok: status >= 200 && status < 300,
  status,
  json: async () => body,
});

test("health menggabungkan baseUrl dan mengembalikan envelope", async () => {
  const fetchFn = fakeFetch(() => resp(200, { success: true, data: { status: "ok" } }));
  const c = new RavaDriveClient({ baseUrl: "https://contoh.test/", fetch: fetchFn });
  const env = await c.health();
  assert.equal(env.data.status, "ok");
  assert.equal(fetchFn.calls[0].url, "https://contoh.test/api/health");
});

test("Bearer dikirim bila token diisi, tidak bila kosong", async () => {
  const withToken = fakeFetch(() => resp(200, { success: true }));
  await new RavaDriveClient({ baseUrl: "https://x.test", token: "ravaa_abc", fetch: withToken }).me();
  assert.equal(new Headers(withToken.calls[0].init.headers).get("Authorization"), "Bearer ravaa_abc");

  const noToken = fakeFetch(() => resp(200, { success: true }));
  await new RavaDriveClient({ baseUrl: "https://x.test", fetch: noToken }).me();
  assert.equal(new Headers(noToken.calls[0].init.headers).get("Authorization"), null);
});

test("login mengirim kredensial JSON ke /api/auth/login", async () => {
  const fetchFn = fakeFetch(() => resp(200, { success: true, user: { id: "u1", role: "admin" } }));
  const c = new RavaDriveClient({ baseUrl: "https://x.test", fetch: fetchFn });
  const env = await c.login("a@b.c", "rahasia");
  assert.equal(env.user.id, "u1");
  assert.equal(fetchFn.calls[0].init.method, "POST");
  assert.deepEqual(JSON.parse(fetchFn.calls[0].init.body), { email: "a@b.c", password: "rahasia" });
});

test("error HTTP menjadi ApiError dengan body mentah", async () => {
  const fetchFn = fakeFetch(() =>
    resp(409, { success: false, error: "Email sudah digunakan", code: "conflict" })
  );
  const c = new RavaDriveClient({ baseUrl: "https://x.test", fetch: fetchFn });
  await assert.rejects(c.post("/api/admin/users", {}), (e) => {
    assert.ok(e instanceof ApiError);
    assert.equal(e.status, 409);
    assert.equal(e.message, "Email sudah digunakan");
    assert.equal(e.body.code, "conflict");
    return true;
  });
});

test("get melempar ApiError juga pada 401 (semantik SDK)", async () => {
  const c = new RavaDriveClient({
    baseUrl: "https://x.test",
    fetch: fakeFetch(() => resp(401, { success: false, error: "Unauthorized" })),
  });
  await assert.rejects(c.me(), (e) => e instanceof ApiError && e.status === 401);
});

test("delete dengan body mengirim JSON body", async () => {
  const fetchFn = fakeFetch(() => resp(200, { success: true }));
  const c = new RavaDriveClient({ baseUrl: "https://x.test", fetch: fetchFn });
  await c.delete("/api/admin/storage-locations", { id: "loc1" });
  assert.equal(fetchFn.calls[0].init.method, "DELETE");
  assert.deepEqual(JSON.parse(fetchFn.calls[0].init.body), { id: "loc1" });
});

test("listFiles mengode folderId", async () => {
  const fetchFn = fakeFetch(() => resp(200, { success: true, data: { files: [] } }));
  const c = new RavaDriveClient({ baseUrl: "https://x.test", fetch: fetchFn });
  await c.listFiles("root folder");
  assert.equal(fetchFn.calls[0].url, "https://x.test/api/files?folderId=root%20folder");
});
