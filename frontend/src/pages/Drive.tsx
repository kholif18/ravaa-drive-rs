//! Halaman Drive — placeholder sementara (port grid/list view menyusul
//! setelah API files selesai di Fase 1).

import { useAuth } from "@/auth";
import { LogOut, HardDrive } from "lucide-react";

export default function DrivePage() {
  const { user, logout } = useAuth();
  const usedBytes = Number(user?.storageUsed || 0);

  return (
    <div className="min-h-dvh bg-[#0A0A0A] text-white">
      <header className="flex items-center justify-between border-b border-white/[0.06] px-6 py-4">
        <div className="flex items-center gap-3">
          <img src="/logo.svg" alt="Ravaa Drive" className="h-8 w-8 object-contain" />
          <span className="text-lg font-bold tracking-tight">Ravaa Drive</span>
          <span className="rounded-full bg-blue-500/10 px-2.5 py-0.5 text-xs text-blue-400">
            Rust — Fase 1
          </span>
        </div>
        <div className="flex items-center gap-4">
          <span className="text-sm text-zinc-400">{user?.fullName || user?.email}</span>
          <button
            onClick={() => void logout()}
            className="flex items-center gap-1.5 rounded-lg border border-white/[0.08] px-3 py-1.5 text-sm text-zinc-300 transition-colors hover:bg-white/[0.04]"
          >
            <LogOut className="h-4 w-4" />
            Keluar
          </button>
        </div>
      </header>

      <main className="mx-auto flex max-w-3xl flex-col items-center gap-4 px-6 py-24 text-center">
        <div className="flex h-16 w-16 items-center justify-center rounded-2xl bg-blue-500/10">
          <HardDrive className="h-8 w-8 text-blue-400" />
        </div>
        <h1 className="text-2xl font-bold">Login berhasil — server Rust terhubung</h1>
        <p className="max-w-md text-sm leading-relaxed text-zinc-400">
          UI drive (grid/list, folder, upload, trash) akan dipindahkan dari repo
          Next.js lama setelah API files selesai. Sesi kamu sudah aktif di
          binary Rust.
        </p>
        <div className="mt-4 grid w-full max-w-sm grid-cols-2 gap-3 text-left text-sm">
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-xs text-zinc-500">Peran</div>
            <div className="font-medium">{user?.role}</div>
          </div>
          <div className="rounded-xl border border-white/[0.06] bg-white/[0.02] p-3">
            <div className="text-xs text-zinc-500">Kuota terpakai</div>
            <div className="font-medium">
              {usedBytes > 0
                ? `${(usedBytes / 1024 / 1024 / 1024).toFixed(2)} GB`
                : "0 B"}
            </div>
          </div>
        </div>
      </main>
    </div>
  );
}
