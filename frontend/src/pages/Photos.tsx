import { useState, useEffect, useCallback, useMemo } from "react";
import { Header } from "@/components/layout/header";
import { FileGrid } from "@/components/drive/file-grid";
import { EmptyState } from "@/components/ui/empty-state";
import { useTheme } from "@/components/providers/theme-provider";
import { SelectionProvider, useSelection, useSelectionSnapshot } from "@/components/providers/selection-provider";
import { MobileActionsProvider } from "@/components/providers/mobile-actions-provider";
import { cn } from "@/lib/utils";
import { Image as ImageIcon } from "lucide-react";
import { ApiError, getJson } from "@/lib/api";

interface FileItem {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
  folderId: string | null;
}

function PhotosContent() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { clearSelection } = useSelection();
  const { count: selectedCount } = useSelectionSnapshot();
  const [files, setFiles] = useState<FileItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [user, setUser] = useState<any>(null);
  const [pluginBlocked, setPluginBlocked] = useState(false);

  const fetchUser = useCallback(async () => {
    const data = await getJson<{ data: { user: { role: string } } }>("/api/auth/me");
    if (data) setUser(data.data.user);
  }, []);
  const fetchPhotos = useCallback(async () => {
    try {
      const data = await getJson<{ data: { files: FileItem[] } }>("/api/files/photos");
      if (data) setFiles(data.data.files);
    } catch (error) {
      // Helper melempar ApiError — plugin-blocked tetap dideteksi
      // dari teks error seperti pola lama.
      if (error instanceof ApiError && error.message.includes("Plugin")) setPluginBlocked(true);
    } finally {
      setIsLoading(false);
    }
  }, []);
  useEffect(() => {
    (async () => {
      try {
        const d = await getJson<{ data: { plugins: string[] } }>("/api/user/plugins");
        if (d && !d.data.plugins.includes("photos")) {
          // Check if user is admin (admin bypass)
          const m = await getJson<{ data: { user: { role: string } } }>("/api/auth/me");
          if (m && m.data.user.role !== "admin") setPluginBlocked(true);
        }
      } catch {}
    })();
    Promise.all([fetchUser(), fetchPhotos()]);
  }, [fetchUser, fetchPhotos]);

  const grouped = useMemo(() => {
    const map = new Map<string, FileItem[]>();
    files.forEach(f => {
      const d = new Date(f.createdAt);
      const key = `${d.getFullYear()}-${String(d.getMonth()+1).padStart(2,"0")}`;
      if (!map.has(key)) map.set(key, []);
      map.get(key)!.push(f);
    });
    return Array.from(map.entries()).sort((a,b)=> b[0].localeCompare(a[0]));
  }, [files]);

  const monthLabel = (key: string) => {
    const [y,m] = key.split("-").map(Number);
    return new Date(y, m-1, 1).toLocaleDateString("id-ID", { month: "long", year: "numeric" });
  };

  if (pluginBlocked) {
    return (
      <div className="flex flex-col h-full">
        <Header title="Photos" showActions={false} user={user} />
        <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
          <div className="w-16 h-16 rounded-2xl bg-amber-500/10 border border-amber-500/20 flex items-center justify-center mb-4"><span className="text-2xl">🔒</span></div>
          <h2 className="text-lg font-semibold text-white">Photos tidak aktif</h2>
          <p className="text-sm text-zinc-400 mt-2 max-w-sm">Fitur Photos tidak aktif untuk akunmu. Hubungi admin untuk mengaktifkan.</p>
          <button onClick={() => location.href = "/drive"} className="mt-4 px-4 py-2 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg">Kembali ke Drive</button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-full">
      <Header title="Photos" showActions={false} user={user} />
      <div className={cn("flex-1 overflow-auto p-6", selectedCount>0 && "pb-28")} onClick={clearSelection}>
        {isLoading ? (
          <div className="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 gap-2">
            {Array.from({length:12}).map((_,i)=><div key={i} className={cn("aspect-square rounded-lg animate-pulse", isDark?"bg-[#1A1A1A]":"bg-slate-200")} />)}
          </div>
        ) : files.length===0 ? (
          <EmptyState icon={<ImageIcon className="w-12 h-12" />} title="No photos" description="Images you upload will appear here grouped by month" />
        ) : (
          <div className="space-y-8">
            {grouped.map(([key, group]) => (
              <div key={key}>
                <h3 className={cn("text-sm font-semibold mb-3 sticky top-0 py-2 backdrop-blur-md z-10", isDark?"text-white bg-[#0A0A0A]/80":"text-slate-800 bg-white/80")}>{monthLabel(key)} <span className="text-xs font-normal text-zinc-500">· {group.length} photos</span></h3>
                <FileGrid files={group} folders={[]} onRefresh={fetchPhotos} />
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export default function PhotosPage() {
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <PhotosContent />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}
