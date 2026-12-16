import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import path from "node:path";

// https://vite.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    // Alias "@" → src, sama seperti tsconfig repo lama — file porting dari
    // app/ & components/ lama bisa dipakai tanpa mengubah import.
    alias: {
      "@": path.resolve(import.meta.dirname, "src"),
    },
  },
  server: {
    // Dev: proxy API ke server Rust (cargo run di port 2713)
    proxy: {
      "/api": {
        target: "http://127.0.0.1:2713",
        changeOrigin: true,
      },
    },
  },
  build: {
    // Hasil build = frontend/dist — disajikan langsung oleh binary Rust
    outDir: "dist",
    sourcemap: false,
  },
});
