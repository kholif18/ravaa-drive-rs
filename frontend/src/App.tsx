//! Routing SPA — menggantikan file-file page.tsx App Router Next.js.

import { Navigate, Route, Routes, useLocation, useParams } from "react-router-dom";
import type { ReactNode } from "react";
import { useAuth } from "@/auth";
import { useTheme } from "@/components/providers/theme-provider";
import { DashboardShell } from "@/components/layout/dashboard-shell";
import LoginPage from "@/pages/Login";
import DrivePage from "@/pages/Drive";
import FolderPage from "@/pages/Folder";
import TrashPage from "@/pages/Trash";
import RecentPage from "@/pages/Recent";
import StarredPage from "@/pages/Starred";
import SharedPage from "@/pages/Shared";
import MySharesPage from "@/pages/MyShares";
import VaultPage from "@/pages/Vault";
import ProfilePage from "@/pages/Profile";
import PreviewPage from "@/pages/Preview";
import NotesPage from "@/pages/Notes";
import TodosPage from "@/pages/Todos";
import CalendarPage from "@/pages/Calendar";
import ContactsPage from "@/pages/Contacts";
import PhotosPage from "@/pages/Photos";
import ActivityPage from "@/pages/Activity";
import DuplicatesPage from "@/pages/Duplicates";
import StorageStatsPage from "@/pages/StorageStats";
import AdminDashboardPage from "@/pages/admin/Dashboard";
import AdminUsersPage from "@/pages/admin/Users";
import AdminSettingsPage from "@/pages/admin/Settings";
import AdminStoragePage from "@/pages/admin/Storage";
import AdminPluginsPage from "@/pages/admin/Plugins";
import SharedLinkPage from "@/pages/SharedLink";
import SharedPreviewPage from "@/pages/SharedPreview";
import MaintenancePage from "@/pages/Maintenance";
import OfficePage from "@/pages/Office";

function Splash() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  return (
    <div
      className={`flex min-h-dvh items-center justify-center ${isDark ? "bg-[#0A0A0A]" : "bg-white"}`}
    >
      <div
        className={`h-8 w-8 animate-spin rounded-full border-2 border-t-blue-500 ${isDark ? "border-white/20" : "border-slate-300"}`}
      />
    </div>
  );
}

/** Guard pengganti middleware.ts: belum sesi → /login?from=… */
function Protected({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();
  const location = useLocation();
  if (loading) return <Splash />;
  if (!user) {
    const from = encodeURIComponent(location.pathname + location.search);
    return <Navigate to={`/login?from=${from}`} replace />;
  }
  return <>{children}</>;
}

/**
 * Pengganti `app/(dashboard)/layout.tsx`: getServerAuth() → useAuth(),
 * lalu bungkus halaman dengan DashboardShell (sidebar + header + mobile nav).
 */
function Dashboard({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();
  if (loading) return <Splash />;
  if (!user) return <Navigate to="/login" replace />;
  return <DashboardShell user={user}>{children}</DashboardShell>;
}

/** Route dashboard terlindungi + ber-shell. */
function dash(element: ReactNode) {
  return (
    <Protected>
      <Dashboard>{element}</Dashboard>
    </Protected>
  );
}

/** "/" — mirror app/page.tsx: redirect ke drive bila sesi, ke login bila tidak. */
function IndexRedirect() {
  const { user, loading } = useAuth();
  if (loading) return <Splash />;
  return user ? <Navigate to="/drive" replace /> : <Navigate to="/login" replace />;
}

/**
 * Pengganti `app/admin/layout.tsx`: belum sesi → /login, bukan admin →
 * /drive; admin tetap dibungkus DashboardShell (sidebar + header).
 */
function AdminOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();
  const location = useLocation();
  if (loading) return <Splash />;
  if (!user) {
    const from = encodeURIComponent(location.pathname + location.search);
    return <Navigate to={`/login?from=${from}`} replace />;
  }
  if (user.role !== "admin") return <Navigate to="/drive" replace />;
  return <Dashboard>{children}</Dashboard>;
}

/**
 * Mirror `next.config.ts` rewrites — link pendek pelanggan toko:
 * `/s/{token}` → `/shared/{token}`, `/s/preview/{token}/{fileId}` dan
 * `/s/{token}/{fileId}` → `/shared/preview/{token}/{fileId}`.
 */
function ShortShareRedirect({ preview }: { preview?: boolean }) {
  const { token = "", fileId = "" } = useParams();
  return (
    <Navigate
      to={
        preview
          ? `/shared/preview/${token}/${fileId}`
          : `/shared/${token}`
      }
      replace
    />
  );
}

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<IndexRedirect />} />
      <Route path="/login" element={<LoginPage />} />
      <Route path="/drive" element={dash(<DrivePage />)} />
      <Route path="/drive/folder/:folderId" element={dash(<FolderPage />)} />
      <Route path="/drive/trash" element={dash(<TrashPage />)} />
      <Route path="/drive/recent" element={dash(<RecentPage />)} />
      <Route path="/drive/starred" element={dash(<StarredPage />)} />
      <Route path="/drive/shared" element={dash(<SharedPage />)} />
      <Route path="/drive/my-shares" element={dash(<MySharesPage />)} />
      <Route path="/drive/photos" element={dash(<PhotosPage />)} />
      <Route path="/drive/profile" element={dash(<ProfilePage />)} />
      {/* Notes & Tasks — mirror app/(dashboard)/{notes,todos}/page.tsx. */}
      <Route path="/notes" element={dash(<NotesPage />)} />
      <Route path="/todos" element={dash(<TodosPage />)} />
      <Route path="/calendar" element={dash(<CalendarPage />)} />
      <Route path="/contacts" element={dash(<ContactsPage />)} />
      {/* Vault E2E opt-in — kunci hanya di memori browser (lihat lib/vault-crypto). */}
      <Route path="/vault" element={dash(<VaultPage />)} />
      {/* Activity — mirror app/(dashboard)/activity/page.tsx. */}
      <Route path="/activity" element={dash(<ActivityPage />)} />
      {/* Duplicates — mirror app/(dashboard)/drive/duplicates/page.tsx. */}
      <Route path="/drive/duplicates" element={dash(<DuplicatesPage />)} />
      {/* Storage stats (Tools) — mirror app/(dashboard)/drive/storage/page.tsx. */}
      <Route path="/drive/storage" element={dash(<StorageStatsPage />)} />
      {/* Admin — mirror app/admin/{page,users,settings,storage,plugins}/page.tsx
          + layout.tsx (guard role: sesi & admin). */}
      <Route path="/admin" element={<AdminOnly><AdminDashboardPage /></AdminOnly>} />
      <Route path="/admin/users" element={<AdminOnly><AdminUsersPage /></AdminOnly>} />
      <Route path="/admin/settings" element={<AdminOnly><AdminSettingsPage /></AdminOnly>} />
      <Route path="/admin/storage" element={<AdminOnly><AdminStoragePage /></AdminOnly>} />
      <Route path="/admin/plugins" element={<AdminOnly><AdminPluginsPage /></AdminOnly>} />
      {/* Preview full-screen: sesi wajib (middleware lama), tanpa shell. */}
      <Route
        path="/preview/:fileId"
        element={
          <Protected>
            <PreviewPage />
          </Protected>
        }
      />
      {/* Share link publik — mirror app/shared/{layout.tsx,[token],preview}.
          Tanpa sesi (publicPaths middleware: `/shared`), tanpa shell. */}
      <Route path="/shared/:token" element={<SharedLinkPage />} />
      <Route path="/shared/preview/:token/:fileId" element={<SharedPreviewPage />} />
      {/* Maintenance — tujuan redirect saat maintenance_block_shares = 1. */}
      <Route path="/maintenance" element={<MaintenancePage />} />
      {/* Office launcher — mirror app/office/[fileId] (publicPaths `/office`):
          sesi ATAU ?token= share, tanpa shell; pindah ke URL Collabora. */}
      <Route path="/office/:fileId" element={<OfficePage />} />
      {/* Link pendek /s/* (next.config.ts rewrites). */}
      <Route path="/s/:token" element={<ShortShareRedirect />} />
      <Route path="/s/preview/:token/:fileId" element={<ShortShareRedirect preview />} />
      <Route path="/s/:token/:fileId" element={<ShortShareRedirect preview />} />
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
