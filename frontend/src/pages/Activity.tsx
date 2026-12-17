import { useEffect, useState } from "react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";
import { Clock, FileText, Folder, Trash2, Share2, Upload, Edit3 } from "lucide-react";
import type { LucideIcon } from "lucide-react";

interface Activity {
  id: string;
  action: string;
  targetType: string;
  targetName: string | null;
  details: string | null;
  createdAt: string;
  user: { email: string; fullName: string | null };
}

const iconMap: Record<string, LucideIcon> = {
  create: Upload,
  update: Edit3,
  delete: Trash2,
  trash: Trash2,
  share: Share2,
  upload: Upload,
  rename: Edit3,
  move: Folder,
};

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
}

export default function ActivityPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [activities, setActivities] = useState<Activity[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [user, setUser] = useState<UserInfo | null>(null);

  useEffect(() => {
    fetch("/api/auth/me", { credentials: "include" })
      .then((r) => r.json())
      .then((d) => {
        if (d.success) setUser(d.data.user as UserInfo);
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    fetch("/api/activity?limit=50")
      .then((r) => r.json())
      .then((d) => {
        if (d.success) setActivities(d.data.activities as Activity[]);
      })
      .finally(() => setIsLoading(false));
  }, []);

  const filtered = activities.filter(
    (a) =>
      !search ||
      `${a.action} ${a.targetType} ${a.targetName || ""} ${a.user.email}`
        .toLowerCase()
        .includes(search.toLowerCase())
  );

  return (
    <div className="flex flex-col h-full">
      <Header
        title="Activity"
        showActions={false}
        user={user}
        customSearchValue={search}
        onCustomSearchChange={setSearch}
        customSearchPlaceholder="Search activity…"
      />
      <div
        className={cn(
          "flex-1 overflow-auto p-6",
          isDark ? "bg-[#0A0A0A]" : "bg-white"
        )}
      >
        {isLoading ? (
          <div className="space-y-2">
            {Array.from({ length: 6 }).map((_, i) => (
              <div
                key={i}
                className={cn(
                  "h-14 rounded-lg animate-pulse",
                  isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
                )}
              />
            ))}
          </div>
        ) : activities.length === 0 ? (
          <div className="text-center py-16">
            <Clock className="w-10 h-10 text-zinc-500 mx-auto mb-3" />
            <p className="text-sm text-zinc-500">Belum ada aktivitas</p>
            <p className="text-xs text-zinc-600">
              Aktivitas upload, share, dan hapus akan muncul di sini
            </p>
          </div>
        ) : filtered.length === 0 ? (
          <div className="text-center py-16">
            <p className="text-sm text-zinc-500">
              Tidak ada hasil untuk "{search}"
            </p>
          </div>
        ) : (
          <div className="space-y-2 max-w-2xl mx-auto">
            {filtered.map((a) => {
              const Icon = iconMap[a.action] || FileText;
              return (
                <div
                  key={a.id}
                  className={cn(
                    "flex gap-3 p-3 rounded-lg border",
                    isDark
                      ? "bg-[#141414] border-white/[0.04]"
                      : "bg-slate-50 border-slate-200"
                  )}
                >
                  <div
                    className={cn(
                      "w-8 h-8 rounded-full flex items-center justify-center shrink-0",
                      isDark ? "bg-[#1A1A1A]" : "bg-white"
                    )}
                  >
                    <Icon className="w-4 h-4 text-zinc-400" />
                  </div>
                  <div className="flex-1 min-w-0">
                    <p
                      className={cn(
                        "text-sm",
                        isDark ? "text-zinc-200" : "text-slate-700"
                      )}
                    >
                      <span className="font-medium">
                        {a.user.fullName || a.user.email}
                      </span>{" "}
                      {a.action} {a.targetType}{" "}
                      {a.targetName && (
                        <span className="font-medium">"{a.targetName}"</span>
                      )}
                    </p>
                    <p className="text-xs text-zinc-500">
                      {new Date(a.createdAt).toLocaleString()}
                    </p>
                    {a.details && (
                      <p className="text-xs text-zinc-600 truncate">
                        {a.details}
                      </p>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
