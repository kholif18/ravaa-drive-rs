//! Helper fetch JSON ke API Rust — bentuk response mengikuti API lama:
//! `{ success: boolean, error?: string, ... }`.
//!
//! Tipe API hasil generate dari OpenAPI (`./api-types`, dibuat
//! `npm run gen:api`) diekspor ulang di sini agar pemanggil bisa
//! memakai `getJson<ApiResponse<"/api/...", "get">>(...)` untuk
//! respons yang skemanya terdefinisi di spec; endpoint yang skema
//! responsnya masih `{}` di sisi server bertipe `unknown` di sini —
//! pakai bentuk manual seperti sebelumnya untuk kasus itu.
//!
//! Selain helper same-origin (cookie sesi browser), modul ini juga
//! menyediakan [`RavaDriveClient`] — klien SDK bertipe yang sama
//! dipakai dari luar SPA (Node, skrip, SDK Python/Go di `sdk/` jauh
//! di sana mengikuti kontrak yang sama): `baseUrl` absolut, token
//! Bearer opsional, dan `fetch` yang bisa diinjeksi untuk test.

import type { components, paths } from "./api-types";

export type { components, paths };

/** Skema komponen OpenAPI (LoginBody, MobileLoginBody, …). */
export type ApiSchemas = components["schemas"];

/** Tipe body respons sukses (200) endpoint tertentu dari spec. */
export type ApiResponse<
  P extends keyof paths,
  M extends keyof paths[P],
> = paths[P][M] extends {
  responses: { 200: { content: { "application/json": infer R } } };
}
  ? R
  : never;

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
   * `code` pada Office, `needsPassword` pada shared link) yang
   * pemanggil masih butuhkan setelah kegagalan.
   */
  readonly body?: unknown;

  constructor(status: number, message: string, field?: string, body?: unknown) {
    super(message);
    this.status = status;
    this.field = field;
    this.body = body;
  }
}

// ── Inti request (dipakai helper same-origin dan RavaDriveClient) ─────────

type FetchFn = typeof fetch;

interface CoreOptions {
  /** "" = same-origin (path relatif apa adanya). */
  baseUrl: string;
  /** Bila diisi, dikirim sebagai `Authorization: Bearer …`. */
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
  opts: { nullOn401?: boolean; tolerateBadJson?: boolean } = {}
): Promise<T | null> {
  const headers = new Headers(init.headers);
  if (init.body !== undefined && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  if (core.token && !headers.has("Authorization")) {
    headers.set("Authorization", `Bearer ${core.token}`);
  }
  const res = await core.fetchFn(joinUrl(core.baseUrl, path), { ...init, headers });
  if (opts.nullOn401 && res.status === 401) return null;
  const data = (await (opts.tolerateBadJson
    ? res.json().catch(() => ({ success: res.ok }))
    : res.json())) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field, data);
  }
  return data as T;
}

const defaultCore: CoreOptions = { baseUrl: "", fetchFn: defaultFetchFn };

/** POST JSON; melempar ApiError bila !success atau HTTP >= 400. */
export async function postJson<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
  return requestJson<T>(defaultCore, path, {
    method: "POST",
    body: JSON.stringify(body),
  }) as Promise<T>;
}

/** PUT JSON; melempar ApiError bila !success atau HTTP >= 400. */
export async function putJson<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
  return requestJson<T>(defaultCore, path, {
    method: "PUT",
    body: JSON.stringify(body),
  }) as Promise<T>;
}

/** PATCH JSON; melempar ApiError bila !success atau HTTP >= 400. */
export async function patchJson<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
  return requestJson<T>(defaultCore, path, {
    method: "PATCH",
    body: JSON.stringify(body),
  }) as Promise<T>;
}

/**
 * DELETE JSON; melempar ApiError bila !success. Body opsional —
 * beberapa endpoint DELETE lama memakai body (mis.
 * `DELETE /api/admin/storage-locations` `{id}`).
 */
export async function deleteJson<T = ApiEnvelope>(path: string, body?: unknown): Promise<T> {
  return requestJson<T>(defaultCore, path, {
    method: "DELETE",
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  }, {
    tolerateBadJson: true,
  }) as Promise<T>;
}

/** GET JSON; null bila 401 (belum sesi). */
export async function getJson<T = ApiEnvelope>(path: string): Promise<T | null> {
  return requestJson<T>(defaultCore, path, {}, { nullOn401: true });
}

/**
 * GET JSON yang **melempar** ApiError juga pada 401 (seperti
 * `RavaDriveClient.get`) — untuk endpoint yang body 401-nya masih
 * dibutuhkan pemanggil (mis. `needsPassword` pada shared link,
 * `code` pada Office).
 */
export async function getJsonStrict<T = ApiEnvelope>(path: string): Promise<T> {
  return requestJson<T>(defaultCore, path, {}) as Promise<T>;
}

// ── SDK client (di luar browser / same-origin absolut) ────────────────────

export interface RavaDriveClientOptions {
  /** URL dasar server, mis. `https://drive.contoh.net`. Tanpa "/" akhir. */
  baseUrl?: string;
  /** JWT sesi / token mobile `ravaa_…` untuk header Authorization. */
  token?: string;
  /** Implementasi fetch (default: global) — diinjeksi pada test. */
  fetch?: FetchFn;
}

/**
 * Klien API Ravaa-Drive untuk pemakai di luar SPA.
 *
 * Perbedaan semantik yang disengaja dari helper same-origin:
 * `get` pada klien ini **melempar** `ApiError` juga pada 401 (bukan
 * `null` seperti `getJson`) — pemakai SDK programatik lebih mudah
 * menangani satu jalur error. Sesi cookie (hasil `login`) diteruskan
 * oleh runtime pemanggil (browser: otomatis same-origin; Node:
 * pasang cookie jar pada fetch kustom, atau pakai `token`).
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

  /** GET JSON; melempar ApiError bila !success atau HTTP >= 400 (termasuk 401). */
  get<T = ApiEnvelope>(path: string): Promise<T> {
    return requestJson<T>(this.core, path, {}) as Promise<T>;
  }

  /** POST JSON; melempar ApiError bila !success atau HTTP >= 400. */
  post<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "POST",
      body: JSON.stringify(body),
    }) as Promise<T>;
  }

  /** PUT JSON; melempar ApiError bila !success atau HTTP >= 400. */
  put<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "PUT",
      body: JSON.stringify(body),
    }) as Promise<T>;
  }

  /** PATCH JSON; melempar ApiError bila !success atau HTTP >= 400. */
  patch<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "PATCH",
      body: JSON.stringify(body),
    }) as Promise<T>;
  }

  /** DELETE JSON; body opsional; melempar ApiError bila !success. */
  delete<T = ApiEnvelope>(path: string, body?: unknown): Promise<T> {
    return requestJson<T>(this.core, path, {
      method: "DELETE",
      ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
    }, {
      tolerateBadJson: true,
    }) as Promise<T>;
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
   * `POST /api/auth/mobile-login` — seperti login, tetapi respons
   * berisi token `ravaa_…` yang bisa dipakai sebagai Bearer.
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

  /** `GET /api/files?folderId=` — daftar satu folder (`root` bila kosong). */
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

  /** `GET /api/search?q=` — cari file/folder (server mengabaikan query < 2 char). */
  search<T = ApiEnvelope>(q: string): Promise<T> {
    return this.get<T>(`/api/search?q=${encodeURIComponent(q)}`);
  }
}
