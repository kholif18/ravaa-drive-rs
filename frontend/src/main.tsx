import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import "./index.css";
import App from "./App";
import { ThemeProvider } from "@/components/providers/theme-provider";
import { ToastProvider } from "@/components/providers/toast-provider";
import { UploadProvider } from "@/components/providers/upload-provider";
import { AuthProvider } from "@/auth";
import { PwaRegister } from "@/components/providers/pwa-register";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {/* Urutan ikut app/layout.tsx lama: Theme > Toast > Upload (widget
        upload global agar tetap jalan saat navigasi halaman). */}
    <ThemeProvider>
      <AuthProvider>
        <ToastProvider>
          <UploadProvider>
            <BrowserRouter>
              <App />
            </BrowserRouter>
          </UploadProvider>
        </ToastProvider>
      </AuthProvider>
    </ThemeProvider>
    {/* Sibling terakhir di <body> — posisi sama dengan app/layout.tsx. */}
    <PwaRegister />
  </StrictMode>,
);
