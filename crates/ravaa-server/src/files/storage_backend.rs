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

/// Backend S3-compatible (feature `s3`).
///
/// Pemetaan lokasi: default (`None`/`"default"`) → bucket dengan
/// key = `rel` persis seperti `filePath` di DB; lokasi kustom
/// terdaftar tetap disk lokal lewat [`LocalBackend`].
/// `put_from_path` memakai multipart manual untuk file > 64 MiB
/// (batas objek tunggal S3 adalah 5 GiB, sedangkan request kita
/// bisa jauh lebih besar).
#[cfg(feature = "s3")]
pub struct S3Backend {
    client: aws_sdk_s3::Client,
    bucket: String,
    local: LocalBackend,
}

#[cfg(feature = "s3")]
impl S3Backend {
    pub fn new(config: &Config) -> Self {
        use aws_sdk_s3::config::{BehaviorVersion, Builder, Credentials, Region};

        let mut builder = Builder::new()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(config.s3_region.clone()));
        if let (Some(key_id), Some(secret)) = (
            config.s3_access_key_id.as_deref(),
            config.s3_secret_access_key.as_deref(),
        ) {
            builder = builder.credentials_provider(Credentials::new(
                key_id,
                secret,
                None,
                None,
                "ravaa-drive",
            ));
        }
        if let Some(endpoint) = config.s3_endpoint.as_deref() {
            // Endpoint kustom (MinIO/S3Mock/self-hosted) → path-style.
            builder = builder.endpoint_url(endpoint).force_path_style(true);
        }
        // Checksum CRC32 bawaan SDK terbaru ditolak sebagian server
        // S3-compatible — turunkan ke WhenRequired agar kompatibel luas.
        builder = builder
            .request_checksum_calculation(
                aws_sdk_s3::config::RequestChecksumCalculation::WhenRequired,
            )
            .response_checksum_validation(
                aws_sdk_s3::config::ResponseChecksumValidation::WhenRequired,
            );
        Self {
            client: aws_sdk_s3::Client::from_conf(builder.build()),
            bucket: config.s3_bucket.clone().unwrap_or_default(),
            local: LocalBackend,
        }
    }

    /// Unggah file lokal `src` ke `key` tanpa menghapus `src`
    /// (pemanggil `put_from_path` yang menghapus setelah sukses).
    async fn upload_path(&self, src: &Path, key: &str) -> Result<(), String> {
        const SINGLE_LIMIT: u64 = 64 * 1024 * 1024;
        const PART_SIZE: u64 = 16 * 1024 * 1024;

        let len = tokio::fs::metadata(src)
            .await
            .map_err(|e| format!("stat spool: {e}"))?
            .len();
        if len <= SINGLE_LIMIT {
            let body = aws_sdk_s3::primitives::ByteStream::from_path(src)
                .await
                .map_err(|e| format!("s3 open spool: {e}"))?;
            self.client
                .put_object()
                .bucket(&self.bucket)
                .key(key)
                .body(body)
                .send()
                .await
                .map_err(|e| format!("s3 put: {e}"))?;
            return Ok(());
        }

        let create = self
            .client
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| format!("s3 create multipart: {e}"))?;
        let upload_id = create
            .upload_id()
            .ok_or_else(|| "s3 create multipart: uploadId kosong".to_string())?
            .to_string();

        let mut file = tokio::fs::File::open(src)
            .await
            .map_err(|e| format!("open spool: {e}"))?;
        let mut parts: Vec<aws_sdk_s3::types::CompletedPart> = Vec::new();
        let mut part_number: i32 = 1;
        let mut offset: u64 = 0;
        let upload_result: Result<(), String> = async {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};

            while offset < len {
                let chunk_len = (len - offset).min(PART_SIZE) as usize;
                let mut buf = vec![0u8; chunk_len];
                file.seek(std::io::SeekFrom::Start(offset))
                    .await
                    .map_err(|e| format!("s3 seek spool: {e}"))?;
                file.read_exact(&mut buf)
                    .await
                    .map_err(|e| format!("s3 read spool: {e}"))?;
                let out = self
                    .client
                    .upload_part()
                    .bucket(&self.bucket)
                    .key(key)
                    .upload_id(&upload_id)
                    .part_number(part_number)
                    .body(aws_sdk_s3::primitives::ByteStream::from(buf))
                    .send()
                    .await
                    .map_err(|e| format!("s3 upload part: {e}"))?;
                let etag = out
                    .e_tag()
                    .ok_or_else(|| "s3 upload part: eTag kosong".to_string())?
                    .to_string();
                parts.push(
                    aws_sdk_s3::types::CompletedPart::builder()
                        .part_number(part_number)
                        .e_tag(etag)
                        .build(),
                );
                offset += chunk_len as u64;
                part_number += 1;
            }
            Ok(())
        }
        .await;

        if let Err(e) = upload_result {
            let _ = self
                .client
                .abort_multipart_upload()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(&upload_id)
                .send()
                .await;
            return Err(e);
        }
        let completed = aws_sdk_s3::types::CompletedMultipartUpload::builder()
            .set_parts(Some(parts))
            .build();
        self.client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(&upload_id)
            .multipart_upload(completed)
            .send()
            .await
            .map_err(|e| format!("s3 complete multipart: {e}"))?;
        Ok(())
    }
}

#[cfg(feature = "s3")]
impl StorageBackend for S3Backend {
    fn put_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
        bytes: &'a [u8],
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            if !is_default_loc(loc) {
                return self.local.put_bytes(state, loc, rel, bytes).await;
            }
            self.client
                .put_object()
                .bucket(&self.bucket)
                .key(rel)
                .body(aws_sdk_s3::primitives::ByteStream::from(bytes.to_vec()))
                .send()
                .await
                .map_err(|e| format!("s3 put: {e}"))?;
            Ok(())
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
            if !is_default_loc(loc) {
                return self.local.put_from_path(state, loc, rel, src).await;
            }
            self.upload_path(src, rel).await?;
            let _ = tokio::fs::remove_file(src).await;
            Ok(())
        })
    }

    fn get_bytes<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<Vec<u8>, String>> {
        Box::pin(async move {
            if !is_default_loc(loc) {
                return self.local.get_bytes(state, loc, rel).await;
            }
            let out = self
                .client
                .get_object()
                .bucket(&self.bucket)
                .key(rel)
                .send()
                .await
                .map_err(|e| format!("s3 get: {e}"))?;
            let agg = out
                .body
                .collect()
                .await
                .map_err(|e| format!("s3 read body: {e}"))?;
            Ok(agg.into_bytes().to_vec())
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

            if !is_default_loc(loc) {
                return self.local.get_stream(state, loc, rel, offset, len).await;
            }
            if len == Some(0) {
                return Ok(futures::stream::empty().boxed());
            }
            let mut req = self.client.get_object().bucket(&self.bucket).key(rel);
            let range = match len {
                Some(l) => Some(format!(
                    "bytes={}-{}",
                    offset,
                    offset.saturating_add(l).saturating_sub(1)
                )),
                None if offset > 0 => Some(format!("bytes={offset}-")),
                None => None,
            };
            if let Some(r) = range {
                req = req.range(r);
            }
            let out = req.send().await.map_err(|e| format!("s3 get: {e}"))?;
            // ByteStream SDK bukan futures::Stream — lewat AsyncRead
            // bawaannya (`into_async_read`) lalu ReaderStream.
            let reader = out.body.into_async_read();
            let stream = ReaderStream::new(reader);
            Ok(stream.map(|r| r.map_err(|e| e.to_string())).boxed())
        })
    }

    fn delete<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Result<(), String>> {
        Box::pin(async move {
            if !is_default_loc(loc) {
                return self.local.delete(state, loc, rel).await;
            }
            // Delete S3 idempoten (objek hilang tetap Ok) — sesuai kontrak trait.
            self.client
                .delete_object()
                .bucket(&self.bucket)
                .key(rel)
                .send()
                .await
                .map_err(|e| format!("s3 delete: {e}"))?;
            Ok(())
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
            match (is_default_loc(from_loc), is_default_loc(to_loc)) {
                (true, true) => {
                    self.client
                        .copy_object()
                        .bucket(&self.bucket)
                        .key(to_rel)
                        .copy_source(format!("{}/{}", self.bucket, from_rel))
                        .send()
                        .await
                        .map_err(|e| format!("s3 copy: {e}"))?;
                    Ok(())
                }
                (true, false) => {
                    // S3 → disk lokal: stream ke file tujuan.
                    use futures::StreamExt;
                    use tokio::io::AsyncWriteExt;

                    let dest = storage::resolve_full_path(state, to_loc, to_rel).await?;
                    if let Some(parent) = dest.parent() {
                        storage::mkdir_0700(parent)?;
                    }
                    let mut stream = self.get_stream(state, from_loc, from_rel, 0, None).await?;
                    let mut file = tokio::fs::File::create(&dest)
                        .await
                        .map_err(|e| format!("create {}: {e}", dest.display()))?;
                    while let Some(chunk) = stream.next().await {
                        let chunk = chunk?;
                        file.write_all(&chunk)
                            .await
                            .map_err(|e| format!("write {}: {e}", dest.display()))?;
                    }
                    file.flush()
                        .await
                        .map_err(|e| format!("flush {}: {e}", dest.display()))?;
                    Ok(())
                }
                (false, true) => {
                    let src = storage::resolve_full_path(state, from_loc, from_rel).await?;
                    self.upload_path(&src, to_rel).await
                }
                (false, false) => {
                    self.local
                        .copy(state, from_loc, from_rel, to_loc, to_rel)
                        .await
                }
            }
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
            self.copy(state, from_loc, from_rel, to_loc, to_rel).await?;
            self.delete(state, from_loc, from_rel).await
        })
    }

    fn local_path<'a>(
        &'a self,
        state: &'a AppState,
        loc: Option<&'a str>,
        rel: &'a str,
    ) -> Fut<'a, Option<PathBuf>> {
        Box::pin(async move {
            if is_default_loc(loc) {
                None
            } else {
                self.local.local_path(state, loc, rel).await
            }
        })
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
                std::sync::Arc::new(S3Backend::new(config))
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
