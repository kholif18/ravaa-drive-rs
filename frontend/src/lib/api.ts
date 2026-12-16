//! Helper fetch JSON ke API Rust — bentuk response mengikuti API lama:
//! `{ success: boolean, error?: string, ... }`.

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
