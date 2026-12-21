import { describe, expect, it } from "vitest";
import { sortItems } from "./sort";

const item = (name: string, extra: Partial<Parameters<typeof sortItems>[0][number]> = {}) => ({
  name,
  createdAt: "2026-01-01T00:00:00.000Z",
  ...extra,
});

describe("sortItems", () => {
  it("mengurutkan nama naik/turun", () => {
    const items = [item("b.txt"), item("a.txt"), item("c.txt")];
    expect(sortItems(items, "name-asc").map((i) => i.name)).toEqual(["a.txt", "b.txt", "c.txt"]);
    expect(sortItems(items, "name-desc").map((i) => i.name)).toEqual(["c.txt", "b.txt", "a.txt"]);
  });

  it("mengurutkan tanggal terbaru/terlama", () => {
    const items = [
      item("lama", { createdAt: "2026-01-01T00:00:00.000Z" }),
      item("baru", { createdAt: "2026-06-01T00:00:00.000Z" }),
    ];
    expect(sortItems(items, "date-newest")[0].name).toBe("baru");
    expect(sortItems(items, "date-oldest")[0].name).toBe("lama");
  });

  it("mengurutkan ukuran (BigInt → number)", () => {
    const items = [item("kecil", { fileSize: 10n }), item("besar", { fileSize: 2048n })];
    expect(sortItems(items, "size-largest")[0].name).toBe("besar");
    expect(sortItems(items, "size-smallest")[0].name).toBe("kecil");
  });

  it("katergori tipe: gambar < dokumen < tak dikenal; seri diurutkan nama", () => {
    const items = [
      item("arsip", { mimeType: "application/zip" }),
      item("foto", { mimeType: "image/png" }),
      item("aneh", { mimeType: "application/x-aneh" }),
      item("dokumen", { mimeType: "application/pdf" }),
    ];
    expect(sortItems(items, "type").map((i) => i.name)).toEqual([
      "foto",
      "dokumen",
      "arsip",
      "aneh",
    ]);
  });

  it("starred lebih dulu hanya bila foldersFirst", () => {
    const items = [
      item("biasa", { isStarred: false }),
      item("bintang", { isStarred: true }),
    ];
    expect(sortItems(items, "name-asc", true)[0].name).toBe("bintang");
    // Mode file di halaman memakai foldersFirst=false → murni nama.
    expect(sortItems(items, "name-asc", false)[0].name).toBe("biasa");
  });

  it("tidak memutasi array asal", () => {
    const items = [item("b"), item("a")];
    sortItems(items, "name-asc");
    expect(items.map((i) => i.name)).toEqual(["b", "a"]);
  });
});
