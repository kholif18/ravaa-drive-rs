//! Routing SPA — menggantikan file-file page.tsx App Router Next.js.

import { Navigate, Route, Routes, useLocation } from "react-router-dom";
import type { ReactNode } from "react";
import { useAuth } from "@/auth";
import LoginPage from "@/pages/Login";
import DrivePage from "@/pages/Drive";

function Splash() {
  return (
    <div className="flex min-h-dvh items-center justify-center bg-[#0A0A0A]">
      <div className="h-8 w-8 animate-spin rounded-full border-2 border-white/20 border-t-blue-500" />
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

/** "/" — mirror app/page.tsx: redirect ke drive bila sesi, ke login bila tidak. */
function IndexRedirect() {
  const { user, loading } = useAuth();
  if (loading) return <Splash />;
  return user ? <Navigate to="/drive" replace /> : <Navigate to="/login" replace />;
}

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<IndexRedirect />} />
      <Route path="/login" element={<LoginPage />} />
      <Route
        path="/drive"
        element={
          <Protected>
            <DrivePage />
          </Protected>
        }
      />
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
