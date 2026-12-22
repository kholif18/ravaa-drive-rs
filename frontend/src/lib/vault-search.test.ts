import { describe, expect, it } from "vitest";
import type { VaultFileMeta } from "./vault-crypto";
import {
  filterVaultEntries,
  sortVaultEntries,
  vaultEntryMatches,
  type VaultSearchEntry,
} from "./vault-search";

function meta(name: string, size: number, mimeType = "text/plain"): VaultFileMeta {
  return {
    v: 1,
    name,
    mimeType,
    size,
    fileIv: "iv",
    wrappedFileKey: "wk",
    wrapIv: "wiv",
  };
}

const entry = (m: VaultFileMeta | null, createdAt = "2026-01-01T00:00:00.000Z"): VaultSearchEntry => ({
  meta: m,
  createdAt,
});

describe("vaultEntryMatches", () => {
  it("query kosong selalu cocok, termasuk entri tak terdekripsi", () => {
    expect(vaultEntryMatches(entry(meta("a.txt", 1)), "")).toBe(true);
    expect(vaultEntryMatches(entry(meta("a.txt", 1)), "   ")).toBe(true);
    expect(vaultEntryMatches(entry(null), "")).toBe(true);
  });

  it("substring nama case-insensitive", () => {
    expect(vaultEntryMatches(entry(meta("Laporan Akhir.PDF", 1)), "laporan")).toBe(true);
    expect(vaultEntryMatches(entry(meta("Laporan Akhir.PDF", 1)), "PDF")).toBe(true);
    expect(vaultEntryMatches(entry(meta("foto.png", 1)), "arsip")).toBe(false);
  });

  it("cocok lewat mime type", () => {
    expect(vaultEntryMatches(entry(meta("data", 1, "application/pdf")), "pdf")).toBe(true);
    expect(vaultEntryMatches(entry(meta("data", 1, "image/png")), "image")).toBe(true);
  });

  it("multi-token bersifat AND (semua token harus cocok)", () => {
    const e = entry(meta("Laporan Keuangan 2026.pdf", 1, "application/pdf"));
    expect(vaultEntryMatches(e, "laporan 2026")).toBe(true);
    expect(vaultEntryMatches(e, "laporan liburan")).toBe(false);
    expect(vaultEntryMatches(e, "keuangan pdf")).toBe(true);
  });

  it("entri tak terdekripsi tidak pernah cocok dengan query berisi", () => {
    expect(vaultEntryMatches(entry(null), "a")).toBe(false);
  });
});

describe("filterVaultEntries", () => {
  it("menyaring tanpa memutasi array asal", () => {
    const entries = [entry(meta("b.txt", 1)), entry(meta("a.pdf", 1, "application/pdf"))];
    const out = filterVaultEntries(entries, "pdf");
    expect(out).toHaveLength(1);
    expect(out[0].meta?.name).toBe("a.pdf");
    expect(entries).toHaveLength(2);
  });
});

describe("sortVaultEntries", () => {
  const entries = [
    entry(meta("b.txt", 50), "2026-01-02T00:00:00.000Z"),
    entry(meta("a.txt", 200), "2026-01-03T00:00:00.000Z"),
    entry(null, "2026-01-04T00:00:00.000Z"),
  ];

  it("date: terbaru dulu", () => {
    expect(sortVaultEntries(entries, "date")[0].createdAt).toContain("2026-01-04");
  });

  it("name: A–Z dengan yang tak terdekripsi di akhir", () => {
    const out = sortVaultEntries(entries, "name");
    expect(out.map((e) => e.meta?.name)).toEqual(["a.txt", "b.txt", undefined]);
  });

  it("size: terbesar dulu dengan yang tak terdekripsi di akhir", () => {
    const out = sortVaultEntries(entries, "size");
    expect(out.map((e) => e.meta?.size)).toEqual([200, 50, undefined]);
  });

  it("tidak memutasi array asal", () => {
    const before = entries.map((e) => e.meta?.name);
    sortVaultEntries(entries, "name");
    expect(entries.map((e) => e.meta?.name)).toEqual(before);
  });
});
