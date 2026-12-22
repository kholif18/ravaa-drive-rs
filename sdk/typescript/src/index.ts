//! SDK TypeScript Ravaa-Drive — klien HTTP API untuk Node 18+.
//!
//! Kontrak yang sama dengan SDK Python (`sdk/python/`) dan Go
//! (`sdk/go/`): semua respons berbentuk envelope JSON
//! `{success, data | error, field?}` dan kegagalan selalu dilempar
//! sebagai [`ApiError`]. Implementasi inti request di sini adalah
//! ekstraksi mandiri dari `frontend/src/lib/api.ts` (yang tetap
//! dipakai SPA internal) — tanpa dependensi runtime; fetch global
//! Node dipakai secara default dan bisa diinjeksi untuk test.
//!
//! Autentikasi: header `Authorization: Bearer <token>` (JWT sesi
//! atau token mobile `ravaa_…` dari `mobileLogin`). Sesi cookie
//! hasil `login()` diteruskan oleh runtime pemanggil (pasang
//! cookie jar pada fetch kustom bila perlu).

export interface ApiEnvelope {
  success: boolean;
  error?: string;
  field?: string;
  [key: string]: unknown;
}

export class ApiError extends Error {
  readonly status: number;
  readonly field?: string;
  /**
   * Envelope JSON mentah dari server bila ada — endpoint tertentu
   * membawa diskriminator ekstra di luar `error`/`field` (mis.
   * `code` pada Office, `needsPassword` pada shared link).
   */
  readonly body?: unknown;

  constructor(status: number, message: string, field?: string, body?: unknown) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.field = field;
    this.body = body;
  }
}

type FetchFn = typeof fetch;

interface CoreOptions {
  baseUrl: string;
  token?: string;
  fetchFn: FetchFn;
}

const defaultFetchFn: FetchFn = (input, init) => fetch(input, init);

function joinUrl(baseUrl: string, path: string): string {
  if (!baseUrl || /^https?:\/\//i.test(path)) return path;
  return `${baseUrl.replace(/\/+$/, "")}/${path.replace(/^\/+/, "")}`;
}

async function requestJson<T>(
  core: CoreOptions,
  path: string,
  init: RequestInit,
  opts: { tolerateBadJson?: boolean } = {}
): Promise<T> {
  const headers = new Headers(init.headers);
  if (init.body !== undefined && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  if (core.token && !headers.has("Authorization")) {
    headers.set("Authorization", `Bearer ${core.token}`);
  }
  const res = await core.fetchFn(joinUrl(core.baseUrl, path), { ...init, headers });
  const data = (await (opts.tolerateBadJson
    ? res.json().catch(() => ({ success: res.ok }))
    : res.json())) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field, data);
  }
  return data as T;
}

export interface RavaDriveClientOptions {
  /** URL dasar server, mis. `https://drive.contoh.net`. */
  baseUrl?: string;
  /** JWT sesi / token mobile `ravaa_…` untuk header Authorization. */
  token?: string;
  /** Implementasi fetch (default: global) — diinjeksi pada test. */
  fetch?: FetchFn;
}

/**
 * Klien API Ravaa-Drive. Semua method melempar [`ApiError`] bila
 * respons `success=false` atau HTTP >= 400 (termasuk 401 — berbeda
 * dari helper SPA `getJson` yang mengembalikan null).
 */
export class RavaDriveClient {
  private readonly core: CoreOptions;

  constructor(options: RavaDriveClientOptions = {}) {
    this.core = {
      baseUrl: options.baseUrl ?? "",
      token: options.token,
      fetchFn: options.fetch ?? defaultFetchFn,
    };
  }

  /** GET JSON. */
  get<T = ApiEnvelope>(path: string): Promise<T> {
    return requestJson<T>(this.core, path, {});
  }

  /** POST JSON. */
  post<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "POST",
      body: JSON.stringify(body),
    });
  }

  /** PUT JSON. */
  put<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "PUT",
      body: JSON.stringify(body),
    });
  }

  /** PATCH JSON. */
  patch<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "PATCH",
      body: JSON.stringify(body),
    });
  }

  /** DELETE JSON; body opsional (beberapa endpoint DELETE memakai body). */
  delete<T = ApiEnvelope>(path: string, body?: unknown): Promise<T> {
    return requestJson<T>(
      this.core,
      path,
      {
        method: "DELETE",
        ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
      },
      { tolerateBadJson: true }
    );
  }

  /** `GET /api/health` — liveness publik. */
  health<T = ApiEnvelope>(): Promise<T> {
    return this.get<T>("/api/health");
  }

  /**
   * `POST /api/auth/login` — respons server berbentuk
   * `{success, user}` (tanpa bungkus `data`, quirk lama) dan sesi
   * dikirim sebagai cookie `token`; JWT-nya tidak ada di body.
   */
  login<T = ApiEnvelope>(email: string, password: string): Promise<T> {
    return this.post<T>("/api/auth/login", { email, password });
  }

  /**
   * `POST /api/auth/mobile-login` — respons berisi token
   * `ravaa_…` yang bisa dipakai sebagai Bearer.
   */
  mobileLogin<T = ApiEnvelope>(
    email: string,
    password: string,
    deviceName?: string
  ): Promise<T> {
    return this.post<T>("/api/auth/mobile-login", {
      email,
      password,
      ...(deviceName ? { deviceName } : {}),
    });
  }

  /** `GET /api/auth/me` — user sesi aktif. */
  me<T = ApiEnvelope>(): Promise<T> {
    return this.get<T>("/api/auth/me");
  }

  /** `POST /api/auth/logout` — hapus cookie sesi. */
  logout<T = ApiEnvelope>(): Promise<T> {
    return this.post<T>("/api/auth/logout", {});
  }

  /** `GET /api/files?folderId=` — daftar satu folder. */
  listFiles<T = ApiEnvelope>(folderId?: string): Promise<T> {
    const q = folderId ? `?folderId=${encodeURIComponent(folderId)}` : "";
    return this.get<T>(`/api/files${q}`);
  }

  /** `POST /api/folders` — buat folder `{name, parentId?}`. */
  createFolder<T = ApiEnvelope>(name: string, parentId?: string): Promise<T> {
    return this.post<T>("/api/folders", {
      name,
      ...(parentId ? { parentId } : {}),
    });
  }

  /** `DELETE /api/files/{fileId}` — pindah file ke trash. */
  deleteFile<T = ApiEnvelope>(fileId: string): Promise<T> {
    return this.delete<T>(`/api/files/${encodeURIComponent(fileId)}`);
  }

  /** `GET /api/search?q=` — cari file/folder. */
  search<T = ApiEnvelope>(q: string): Promise<T> {
    return this.get<T>(`/api/search?q=${encodeURIComponent(q)}`);
  }
}
