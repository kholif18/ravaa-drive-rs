---
name: frontend
description: Konvensi frontend ravaa-drive (React 19 + Vite 8 + Tailwind 4 + TS) — struktur halaman, helper API, SelectionProvider/data-selectable-id, ikon Kora vs Lucide, tema gelap, dan verifikasi build. Use saat mengubah React/Vite/Tailwind, menambah halaman, dialog, grid/list file, atau saat build frontend gagal. Triggers pada "frontend", "halaman", "komponen", "grid", "list", "seleksi", "icon", "tailwind", "vite", "react".
---

# Frontend (SPA React + Vite)

## Peta cepat

```
frontend/src/
├── App.tsx            # react-router: semua route di sini
├── main.tsx           # entry + provider global
├── auth.tsx           # konteks sesi (useAuth)
├── index.css          # Tailwind 4: @import, @theme, @custom-variant dark
├── pages/             # 1 halaman = 1 route (Drive, Folder, Preview, Calendar, …)
├── components/
│   ├── ui/            # modal, button, spinner, dll — PAKAI INI, jangan bikin baru sembarangan
│   ├── drive/         # file-grid, file-list, action-bar, kora-icon, dialogs, details-panel
│   ├── layout/        # sidebar, header, mobile-nav
│   ├── providers/     # selection, theme, sidebar, upload, toast, mobile-actions
│   ├── notes/ auth/
├── hooks/             # use-area-selection, use-keyboard-shortcuts, use-item-drag, …
└── lib/               # api.ts (getJson/postJson), utils.ts (cn), sort, file-categories, …
```

- **Alias `@` → `src`** — impor selalu `@/components/…`, `@/lib/api`.
- Dev: `npm run dev` (proxy `/api` → `127.0.0.1:2713`); build:
  `npm run build` = `tsc -b && vite build` → `frontend/dist` (disajikan binary Rust).

## Aturan inti

1. **Fetch API hanya via `@/lib/api`**: `getJson` (null pada 401), `postJson`,
   `putJson`, `patchJson`, `deleteJson` — melempar `ApiError` (ada `status`,
   `field`) bila `!success`. Jangan `fetch("/api/…")` mentah.
2. **Conditional class pakai `cn()`** dari `@/lib/utils` (clsx + tailwind-merge).
3. **Naming**: file `kebab-case.tsx`; ekspor komponen `PascalCase`; boolean
   `is/has/can`; handler `handleX`; prop callback `onX`.
4. **Urutan isi file**: imports → types → konstanta → helper luar → komponen
   utama → sub-komponen. (Repo ini SPA Vite: tidak ada directive `"use client"`.)
5. **Tailwind 4 tanpa config file** — token warna & varian dark ada di
   `src/index.css`. Susunan kelas: layout → box → typography → visual →
   interactive; cek mode gelap dengan pola `isDark` yang dipakai komponen
   sekitar.
6. **Jangan hardcode URL API** — pakai path relatif (`/api/...`), karena SPA
   disajikan dari origin yang sama.

## Selection system (paling rapuh — baca sebelum menyentuh grid/list)

- Halaman yang merender `FileGrid`/`FileList` **WAJIB** membungkus isi dengan
  `<SelectionProvider>`: `Drive`, `Folder`, `Shared`, `Starred`, `Recent`,
  `Trash`, `Photos`. Pola: halaman hanya membungkus, semua state di komponen
  isi. Tanpa ini → error `useSelection must be used within a SelectionProvider`.
- Item punya `data-selectable-id` + `data-selectable-type="file|folder"`;
  klik item `stopPropagation()` dulu, `e.detail === 2` → buka/preview.
- **`setAllItems` dimiliki `FileGrid`/`FileList`** (urutan tampil: folder dulu
  baru file) — dipakai Ctrl+A & rentang shift. **Halaman tidak boleh memanggil
  `setAllItems`** (panggilan salah urutan bikin rentang shift-select salah).
- **Overlay wajib `data-modal-overlay="true"`** (Modal, DetailsPanel,
  photo-lightbox, action-bar, mobile-nav) supaya marquee tidak mulai dari
  dalam dialog.
- Jangan pasang listener mouse di container grid — marquee memakai window-level
  listener sekali pasang (lihat `hooks/use-area-selection.ts`). Aturan
  invariant (band content-space, cache rect saat mousedown, rAF throttle,
  drag-click guard, auto-scroll tepi, kelas `.drag-selecting`) ada di dalam
  file itu — baca dulu sebelum mengubah.
- `use-keyboard-shortcuts.ts`: Ctrl+A, Delete (trash/hapus), Escape (clear).

## Ikon

| Untuk | Pakai |
|---|---|
| Folder & tipe file (kartu, baris, thumb, preview fallback) | **Kora** full-color SVG via `KoraFolderIcon` / `KoraFileIcon` (`components/drive/kora-icon.tsx`, mapping `getKoraFileIcon(name, mimeType)`), sumber di `public/icons/kora/` |
| Aksi UI (tombol, menu, nav, status, chevron) | **Lucide** |

- `<img>` Kora wajib `draggable={false}` + `pointer-events-none`.
- Tambah tipe file baru: salin SVG Kora ke `public/icons/kora/`, tambah cabang
  di `getKoraFileIcon` (cek ekstensi DAN mimeType) sebelum fallback generik.

## Dialog & pola UI yang sudah ada

- Modal: `components/ui/modal.tsx` (`Modal`, `ModalHeader`, `ModalBody`,
  `ModalFooter`) — jangan bikin overlay sendiri.
- Dialog besar: `share-dialog`, `bulk-move-dialog`, `move-dialog`,
  `versions-dialog`, `create-folder-modal`, `create-text-file-modal`,
  `create-office-file-modal`, `upload-modal`, `details-panel`.
- Context menu: `item-card-menu` (touch disupres — hanya `pointerType === "touch"`).
- Empty state pakai ilustrasi inline; loading = spinner tengah.
- ActionBar muncul saat `selectedCount > 0` (fixed bottom).
- Toast lewat `toast-provider`; upload antre lewat `upload-provider`.

## Verifikasi

```bash
cd frontend && npm run build     # tsc -b && vite build — WAJIB lulus
cd frontend && npm run lint      # oxlint (opsional, cepat)
```
- Build saat ini masih memunculkan warning `INEFFECTIVE_DYNAMIC_IMPORT`
  (share-dialog, bulk-move-dialog) — **known issue**, bukan regresi baru.
