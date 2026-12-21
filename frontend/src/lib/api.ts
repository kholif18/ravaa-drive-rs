//! Helper fetch JSON ke API Rust — bentuk response mengikuti API lama:
//! `{ success: boolean, error?: string, ... }`.
//!
//! Tipe API hasil generate dari OpenAPI (`./api-types`, dibuat
//! `npm run gen:api`) diekspor ulang di sini agar pemanggil bisa
//! memakai `getJson<ApiResponse<"/api/...", "get">>(...)` untuk
//! respons yang skemanya terdefinisi di spec; endpoint yang skema
//! responsnya masih `{}` di sisi server bertipe `unknown` di sini —
//! pakai bentuk manual seperti sebelumnya untuk kasus itu.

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

  constructor(status: number, message: string, field?: string) {
    super(message);
    this.status = status;
    this.field = field;
  }
}

/** POST JSON; melempar ApiError bila !success atau HTTP >= 400. */
export async function postJson<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
  const res = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = (await res.json()) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field);
  }
  return data as T;
}

/** PATCH JSON; melempar ApiError bila !success atau HTTP >= 400. */
export async function patchJson<T = ApiEnvelope>(path: string, body: unknown): Promise<T> {
  const res = await fetch(path, {
    method: "PATCH",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = (await res.json()) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field);
  }
  return data as T;
}

/** DELETE JSON tanpa body; melempar ApiError bila !success. */
export async function deleteJson<T = ApiEnvelope>(path: string): Promise<T> {
  const res = await fetch(path, { method: "DELETE" });
  const data = (await res.json().catch(() => ({ success: res.ok }))) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field);
  }
  return data as T;
}

/** GET JSON; null bila 401 (belum sesi). */
export async function getJson<T = ApiEnvelope>(path: string): Promise<T | null> {
  const res = await fetch(path);
  if (res.status === 401) return null;
  const data = (await res.json()) as ApiEnvelope;
  if (!res.ok || !data.success) {
    throw new ApiError(res.status, data.error ?? "Request gagal", data.field);
  }
  return data as T;
}
