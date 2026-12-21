//! Lapisan backend penyimpanan byte — abstraksi `StorageBackend` di atas
//! operasi baca/tulis/hapus/salin byte file.
//!
//! Semua metode bekerja dengan `(loc, rel)` — `rel` adalah `filePath`
//! relatif terhadap root lokasi, persis seperti tersimpan di DB —
//! sehingga pemanggil cukup memakai helper di `storage.rs`
//! (`write_bytes`, `read_bytes`, `put_from_path`, `copy_bytes`,
//! `get_stream`, `delete_file_bytes`, `move_file_bytes`) dan tidak
//! berubah bentuk saat backend diganti.
//!
//! Implementasi:
//! - [`LocalBackend`] — filesystem lokal; perilaku identik kode lama
//!   (resolve root per lokasi + operasi `tokio::fs`).
//! - `S3Backend` (feature `s3`) — lokasi default (`None`/`"default"`)
//!   diarahkan ke bucket S3-compatible; lokasi kustom terdaftar tetap
//!   disk lokal.
//!
//! File scratch lokal (spool upload multipart, `.chunks`, cache
//! thumbnail) tetap di disk pada kedua backend — hanya byte file
//! "resmi" (yang `filePath`-nya tercatat di DB) yang melewati trait ini.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use bytes::Bytes;
use futures::stream::BoxStream;
use tokio::io::AsyncSeekExt;
use tokio_util::io::ReaderStream;

use crate::config::{Config, StorageBackendKind};
use crate::files::storage;
use crate::state::AppState;

/// Future ter-boxing untuk metode trait (object-safe tanpa dependensi
/// `async-trait`).
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Stream byte hasil baca — error stream dipetakan ke `String` agar
/// dapat langsung dipakai `axum::body::Body::from_stream`.
pub type ByteStream = BoxStream<'static, Result<Bytes, String>>;

/// Lokasi default (tanpa lokasi / `"default"`) — satu-satunya lokasi
/// yang diarahkan ke S3 pada backend S3.
#[cfg_attr(not(feature = "s3"), allow(dead_code))]
fn is_default_loc(loc: Option<&str>) -> bool {
    matches!(loc, None | Some(storage::DEFAULT_LOCATION_ID))
}

/// Abstraksi penyimpanan byte file. Lihat catatan modul untuk peta
/// metode ↔ helper lama di `storage.rs`.
pub trait StorageBackend: Send + Sync {
    /// Tulis penuh `bytes` ke `(loc, rel)` — semantik tulis-atomik
    /// lokal (temp + rename); direktori induk dibuat bila perlu.
    fn put_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        bytes: &'a [u8],
    ) -> Fut<'a, Result<(), String>>;

    /// Simpan isi file lokal `src` ke `(loc, rel)` dengan semantik
    /// *move* (sumber hilang setelah berhasil) — jalur finalisasi
    /// upload dari spool temp.
    fn put_from_path<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        src: &'a Path,
    ) -> Fut<'a, Result<(), String>>;

    /// Baca seluruh isi `(loc, rel)` ke memori.
    fn get_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<Vec<u8>, String>>;

    /// Stream isi `(loc, rel)` mulai `offset` sepanjang `len` byte
    /// (`None` = sampai akhir) — untuk download/Range/WebDAV GET.
    fn get_stream<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        offset: u64,
        len: Option<u64>,
    ) -> Fut<'a, Result<ByteStream, String>>;

    /// Hapus `(loc, rel)`; objek tidak ada → `Ok` (idempoten).
    fn delete<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<(), String>>;

    /// Salin `(from_loc, from_rel)` → `(to_loc, to_rel)`; sumber tetap.
    fn copy<'a>(
        &'a self,
        state: &'a AppState,
        from_loc: Option<&'a str>,
        from_rel: &'a str,
        to_loc: Option<&'a str>,
        to_rel: &'a str,
    ) -> Fut<'a, Result<(), String>>;

    /// Pindahkan `(from_loc, from_rel)` → `(to_loc, to_rel)`; sumber
    /// hilang setelah berhasil (semantik `moveFileBytes` lama).
    fn relocate<'a>(
        &'a self,
        state: &'a AppState,
        from_loc: Option<&'a str>,
        from_rel: &'a str,
        to_loc: Option<&'a str>,
        to_rel: &'a str,
    ) -> Fut<'a, Result<(), String>>;

    /// Path filesystem lokal bila backend melayani `(loc, rel)` dari
    /// disk; `None` untuk objek S3. Dipakai jalur yang memang butuh
    /// file fisik (ffmpeg thumbnail, arsip ZIP `spawn_blocking`).
    fn local_path<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Option<PathBuf>>;
}

/// Backend filesystem lokal — perilaku lama persis.
pub struct LocalBackend;

impl LocalBackend {
    async fn full(state: &AppState, loc: Option<&str>, rel: &str) -> Result<PathBuf, String> {
        storage::resolve_full_path(state, loc, rel).await
    }
}

impl StorageBackend for LocalBackend {
    fn put_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        bytes: &'a [u8],
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            let full = Self::full(state, loc, rel).await?;
            if let Some(parent) = full.parent() {
                storage::mkdir_0700(parent)?;
            }
            storage::write_file_atomic(&full, bytes).await
        })
    }

    fn put_from_path<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        src: &'a Path,
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            let full = Self::full(state, loc, rel).await?;
            if let Some(parent) = full.parent() {
                storage::mkdir_0700(parent)?;
            }
            // Semantik move_or_copy lama: rename, gagal → copy + unlink.
            match tokio::fs::rename(src, &full).await {
                Ok(()) => Ok(()),
                Err(_) => {
                    tokio::fs::copy(src, &full)
                        .await
                        .map_err(|e| format!("copy final: {e}"))?;
                    let _ = tokio::fs::remove_file(src).await;
                    Ok(())
                }
            }
        })
    }

    fn get_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<Vec<u8>, String>> {
        Box::pin(async move {
            let full = Self::full(state, loc, rel).await?;
            tokio::fs::read(&full)
                .await
                .map_err(|e| format!("read {}: {e}", full.display()))
        })
    }

    fn get_stream<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        offset: u64,
        len: Option<u64>,
    ) -> Fut<'a, Result<ByteStream, String>> {
        Box::pin(async move {
            use futures::StreamExt;

            let full = Self::full(state, loc, rel).await?;
            let mut file = tokio::fs::File::open(&full)
                .await
                .map_err(|e| format!("open {}: {e}", full.display()))?;
            if file.seek(std::io::SeekFrom::Start(offset)).await.is_err() {
                // Quirk lama (`bytes::stream`): seek gagal → body kosong.
                return Ok(futures::stream::empty().boxed());
            }
            let reader = ReaderStream::new(file);
            let limit = len.unwrap_or(u64::MAX);
            let limited = futures::stream::unfold((reader, limit), |(mut r, rem)| async move {
                if rem == 0 {
                    return None;
                }
                match r.next().await {
                    Some(Ok(chunk)) => {
                        let take = (chunk.len() as u64).min(rem) as usize;
                        let out = chunk.slice(..take);
                        Some((Ok::<_, std::io::Error>(out), (r, rem - take as u64)))
                    }
                    Some(Err(e)) => Some((Err(e), (r, rem))),
                    None => None,
                }
            });
            Ok(limited.map(|r| r.map_err(|e| e.to_string())).boxed())
        })
    }

    fn delete<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            // Seperti `deleteFile` lama di pemanggil: error resolve
            // diteruskan, unlink gagal (termasuk tak ada) ditelan pemanggil.
            let full = Self::full(state, loc, rel).await?;
            match tokio::fs::remove_file(&full).await {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("unlink {}: {e}", full.display())),
            }
        })
    }

    fn copy<'a>(
        &'a self,
        state: &'a AppState,
        from_loc: Option<&'a str>,
        from_rel: &'a str,
        to_loc: Option<&'a str>,
        to_rel: &'a str,
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            let from = Self::full(state, from_loc, from_rel).await?;
            let to = Self::full(state, to_loc, to_rel).await?;
            if let Some(parent) = to.parent() {
                storage::mkdir_0700(parent)?;
            }
            tokio::fs::copy(&from, &to)
                .await
                .map_err(|e| format!("copy: {e}"))?;
            Ok(())
        })
    }

    fn relocate<'a>(
        &'a self,
        state: &'a AppState,
        from_loc: Option<&'a str>,
        from_rel: &'a str,
        to_loc: Option<&'a str>,
        to_rel: &'a str,
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            // Identik `moveFileBytes` lama: mkdir parent, rename,
            // gagal → copy + unlink.
            let from = Self::full(state, from_loc, from_rel).await?;
            let to = Self::full(state, to_loc, to_rel).await?;
            if let Some(parent) = to.parent() {
                storage::mkdir_0700(parent)?;
            }
            match tokio::fs::rename(&from, &to).await {
                Ok(()) => Ok(()),
                Err(_) => {
                    tokio::fs::copy(&from, &to)
                        .await
                        .map_err(|e| format!("copy: {e}"))?;
                    tokio::fs::remove_file(&from)
                        .await
                        .map_err(|e| format!("unlink: {e}"))?;
                    Ok(())
                }
            }
        })
    }

    fn local_path<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Option<PathBuf>> {
        Box::pin(async move { Self::full(state, loc, rel).await.ok() })
    }
}

/// Bangun backend dari konfigurasi — dipanggil `AppState::new`.
/// Kesalahan konfigurasi S3 sudah digagalkan di `Config::from_env`;
/// di sini hanya tersisa fallback defensif bila Config dibangun
/// manual (test) dengan `storage_backend == S3` tanpa build `s3`.
pub fn build_backend(config: &Config) -> std::sync::Arc<dyn StorageBackend> {
    match config.storage_backend {
        StorageBackendKind::Local => std::sync::Arc::new(LocalBackend),
        StorageBackendKind::S3 => {
            #[cfg(feature = "s3")]
            {
                // TODO(wave-2): S3Backend — stub fallback sampai
                // implementasi S3 mendarat di commit berikutnya.
                let _ = config;
                eprintln!("warning: S3 backend not implemented yet — falling back to local disk");
                return std::sync::Arc::new(LocalBackend);
            }
            #[cfg(not(feature = "s3"))]
            {
                eprintln!(
                    "warning: STORAGE_BACKEND=s3 but binary built without `s3` feature — falling back to local disk"
                );
                std::sync::Arc::new(LocalBackend)
            }
        }
    }
}
