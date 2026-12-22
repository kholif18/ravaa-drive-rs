/**
 * Downloads every selected item (files + folder trees) as one ZIP via the
 * bulk-download API, then triggers the browser save. Shared by the desktop
 * right-click menu and the mobile bottom bar "⋯ More" menu.
 */
export async function bulkDownload(ids: string[]): Promise<void> {
  // Respons biner (blob ZIP) — fetch mentah yang sah (helper khusus JSON).
  const res = await fetch("/api/files/bulk-download", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ ids }),
  });
  if (!res.ok) {
    console.error("Bulk download failed:", res.status);
    return;
  }
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `ravaa-drive-${new Date().toISOString().slice(0, 10)}.zip`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}