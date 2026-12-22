import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ApiError,
  RavaDriveClient,
  deleteJson,
  getJson,
  getJsonStrict,
  postJson,
  putJson,
} from "./api";

interface FakeCall {
  url: string;
  init: RequestInit;
}

function fakeResponse(status: number, body: unknown) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as Response;
}

function stubFetch(handler: (call: FakeCall) => Response | Promise<Response>) {
  const calls: FakeCall[] = [];
  const fake = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: FakeCall = { url: String(input), init: init ?? {} };
    calls.push(call);
    return handler(call);
  }) as unknown as typeof fetch;
  vi.stubGlobal("fetch", fake);
  return calls;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("helper same-origin", () => {
  it("postJson mengirim body JSON dan mengembalikan envelope", async () => {
    const calls = stubFetch(() => fakeResponse(200, { success: true, data: { id: "1" } }));
    const out = await postJson<{ data: { id: string } }>("/api/folders", { name: "Arsip" });
    expect(out.data.id).toBe("1");
    expect(calls[0].init.method).toBe("POST");
    expect(JSON.parse(String(calls[0].init.body))).toEqual({ name: "Arsip" });
    expect(new Headers(calls[0].init.headers).get("Content-Type")).toContain("application/json");
  });

  it("postJson melempar ApiError (status+field) bila !success", async () => {
    stubFetch(() =>
      fakeResponse(401, { success: false, error: "Password salah", field: "password" })
    );
    await expect(postJson("/api/auth/login", {})).rejects.toMatchObject({
      status: 401,
      message: "Password salah",
      field: "password",
    });
    await expect(postJson("/api/auth/login", {})).rejects.toBeInstanceOf(ApiError);
  });

  it("putJson mengirim PUT (helper yang sebelumnya belum ada)", async () => {
    const calls = stubFetch(() => fakeResponse(200, { success: true }));
    await putJson("/api/x", { v: 1 });
    expect(calls[0].init.method).toBe("PUT");
  });

  it("getJson mengembalikan null pada 401 tanpa mem-parsing body", async () => {
    stubFetch(
      () =>
        ({
          ok: false,
          status: 401,
          json: async () => {
            throw new Error("body tidak boleh dibaca pada 401");
          },
        }) as unknown as Response
    );
    await expect(getJson("/api/auth/me")).resolves.toBeNull();
  });

  it("ApiError membawa envelope mentah (diskriminator ekstra server)", async () => {
    stubFetch(() =>
      fakeResponse(409, { success: false, error: "konflik", code: "plugin", needsPassword: true })
    );
    const err = await postJson("/api/share", {}).catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).body).toMatchObject({ code: "plugin", needsPassword: true });
  });

  it("getJsonStrict melempar pada 401 alih-alih null (body terbaca)", async () => {
    stubFetch(() =>
      fakeResponse(401, { success: false, error: "Password required", needsPassword: true })
    );
    const err = await getJsonStrict("/api/shared/abc").catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(401);
    expect((err as ApiError).body).toMatchObject({ needsPassword: true });
    // Kontras dengan getJson yang mengembalikan null pada 401.
    await expect(getJson("/api/shared/abc")).resolves.toBeNull();
  });

  it("getJson melempar ApiError pada error selain 401", async () => {
    stubFetch(() => fakeResponse(500, { success: false, error: "Internal server error" }));
    await expect(getJson("/api/files")).rejects.toMatchObject({ status: 500 });
  });

  it("deleteJson mentoleransi body non-JSON selama HTTP ok", async () => {
    stubFetch(
      () =>
        ({
          ok: true,
          status: 200,
          json: async () => {
            throw new SyntaxError("bukan JSON");
          },
        }) as unknown as Response
    );
    await expect(deleteJson("/api/files/1")).resolves.toMatchObject({ success: true });
  });

  it("deleteJson mengirim body JSON bila diberikan (DELETE ber-body lama)", async () => {
    const calls = stubFetch(() => fakeResponse(200, { success: true }));
    await deleteJson("/api/admin/storage-locations", { id: "loc1" });
    expect(calls[0].init.method).toBe("DELETE");
    expect(JSON.parse(String(calls[0].init.body))).toEqual({ id: "loc1" });
  });
});

describe("RavaDriveClient", () => {
  it("menggabungkan baseUrl tanpa slash ganda dan mengirim Bearer", async () => {
    const client = new RavaDriveClient({
      baseUrl: "https://contoh.test/",
      token: "ravaa_abc",
      fetch: (async (input: RequestInfo | URL, init?: RequestInit) => {
        expect(String(input)).toBe("https://contoh.test/api/health");
        expect(new Headers(init?.headers).get("Authorization")).toBe("Bearer ravaa_abc");
        return fakeResponse(200, { success: true, data: { status: "ok" } });
      }) as unknown as typeof fetch,
    });
    await expect(client.health()).resolves.toMatchObject({ success: true });
  });

  it("tidak mengirim Authorization bila token tidak diisi", async () => {
    const seen: (string | null)[] = [];
    const client = new RavaDriveClient({
      baseUrl: "https://contoh.test",
      fetch: (async (_input: RequestInfo | URL, init?: RequestInit) => {
        seen.push(new Headers(init?.headers).get("Authorization"));
        return fakeResponse(200, { success: true });
      }) as unknown as typeof fetch,
    });
    await client.me();
    expect(seen).toEqual([null]);
  });

  it("get pada klien melempar ApiError juga pada 401 (beda dari getJson)", async () => {
    const client = new RavaDriveClient({
      baseUrl: "https://contoh.test",
      fetch: (async () =>
        fakeResponse(401, { success: false, error: "Unauthorized" })) as unknown as typeof fetch,
    });
    await expect(client.me()).rejects.toMatchObject({ status: 401 });
  });

  it("login mengirim kredensial ke /api/auth/login", async () => {
    const calls: FakeCall[] = [];
    const client = new RavaDriveClient({
      baseUrl: "https://contoh.test",
      fetch: (async (input: RequestInfo | URL, init?: RequestInit) => {
        calls.push({ url: String(input), init: init ?? {} });
        return fakeResponse(200, { success: true, user: { id: "u1", role: "admin" } });
      }) as unknown as typeof fetch,
    });
    const out = await client.login<ApiEnvelopeLike>("a@b.c", "rahasia");
    expect(out.user).toMatchObject({ id: "u1" });
    expect(calls[0].url).toBe("https://contoh.test/api/auth/login");
    expect(JSON.parse(String(calls[0].init.body))).toEqual({
      email: "a@b.c",
      password: "rahasia",
    });
  });

  it("listFiles meng-encode folderId; createFolder melewatkan parentId kosong", async () => {
    const urls: string[] = [];
    const bodies: string[] = [];
    const client = new RavaDriveClient({
      baseUrl: "https://contoh.test",
      fetch: (async (input: RequestInfo | URL, init?: RequestInit) => {
        urls.push(String(input));
        bodies.push(String(init?.body ?? ""));
        return fakeResponse(200, { success: true });
      }) as unknown as typeof fetch,
    });
    await client.listFiles("folder dengan spasi");
    await client.createFolder("Baru");
    expect(urls[0]).toBe(
      "https://contoh.test/api/files?folderId=folder%20dengan%20spasi"
    );
    expect(JSON.parse(bodies[1])).toEqual({ name: "Baru" });
  });
});

interface ApiEnvelopeLike {
  success: boolean;
  user?: { id: string; role: string };
  [key: string]: unknown;
}
