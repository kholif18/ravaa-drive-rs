import { describe, expect, it } from "vitest";
import { formatFileSize, formatRelativeTime, getFileExtension, getMimeType, isImageFile } from "./utils";

describe("formatFileSize", () => {
  it("memformat ukuran umum", () => {
    expect(formatFileSize(0)).toBe("0 Bytes");
    expect(formatFileSize(512)).toBe("512 Bytes");
    expect(formatFileSize(1024)).toBe("1 KB");
    expect(formatFileSize(1536)).toBe("1.5 KB");
    expect(formatFileSize(1024 * 1024)).toBe("1 MB");
    expect(formatFileSize(1024 * 1024 * 1024)).toBe("1 GB");
  });
});

describe("formatRelativeTime", () => {
  it("label relatif untuk waktu dekat", () => {
    expect(formatRelativeTime(new Date(Date.now() - 30_000).toISOString())).toBe("just now");
    expect(formatRelativeTime(new Date(Date.now() - 5 * 60_000))).toBe("5m ago");
    expect(formatRelativeTime(new Date(Date.now() - 3 * 3_600_000))).toBe("3h ago");
    expect(formatRelativeTime(new Date(Date.now() - 2 * 86_400_000))).toBe("2d ago");
  });
});

describe("getFileExtension / getMimeType", () => {
  it("ekstensi huruf kecil dari segmen terakhir", () => {
    expect(getFileExtension("Foto.PASAR.GZ")).toBe("gz");
    expect(getFileExtension("catatan.txt")).toBe("txt");
  });

  it("mime dari ekstensi dengan fallback octet-stream", () => {
    expect(getMimeType("a.png")).toBe("image/png");
    expect(getMimeType("dokumen.PDF")).toBe("application/pdf");
    expect(getMimeType("aneh.xyzunknown")).toBe("application/octet-stream");
  });

  it("isImageFile mengikuti mime hasil lookup", () => {
    expect(isImageFile("foto.jpg")).toBe(true);
    expect(isImageFile("dokumen.pdf")).toBe(false);
  });
});
