//! `GET /api/search` — mirror `app/api/search/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - `q` kosong ATAU `trim` < 2 **unit UTF-16** → hasil kosong sukses
//!   (`String.length` JS);
//! - `searchTerm = q.trim()` tanpa batas panjang (beda notes yang
//!   `slice(0, 100)`);
//! - pencarian folder **TANPA filter `isTrashed`** — folder di trash tetap
//!   muncul (ikut kode lama);
//! - `contains` Prisma → `LIKE` mentah pola `%term%` (wildcard `%`/`_` di
//!   kueri ikut aktif — pola yang sama dipakai notes.rs);
//! - snippet: posisi dihitung dari konten yang sudah di-`toLowerCase`,
//!   tapi irisannya diambil dari konten ASLI dengan panjang `term` asli
//!   (index bisa meleset bila lowercase mengubah panjang — ikut JS);
//! - urutan hasil: yang cocok-nama dulu, lalu `localeCompare` (dipetakan ke
//!   perbandingan case-insensitive + tie-break urutan byte), stabil;
//! - `location` = jalur folder dari **seluruh** folder pemilik (tanpa
//!   filter trashed), bagian digabung `"/"`, kosong → `"My Drive"`;
//! - error apa pun → 500 `"Internal server error"` (bukan
//!   `"Kesalahan server"` — ikut pesan route lama).

use axum::extract::{Extension, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::{file_json, folder_json};
use crate::js::slice_utf16_range;
use crate::state::AppState;

/// Konteks karakter yang disimpan di tiap sisi kecocokan konten (JS:
/// `SNIPPET_PAD`).
const SNIPPET_PAD: usize = 60;
/// Batas hasil tiap kueri (`take: 20` Prisma) dan slice akhir `merged`.
const MAX_RESULTS: usize = 20;

#[derive(Debug, Default, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
}

/// `String.length` JS — jumlah unit UTF-16.
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `buildSnippet(content, term)` → `(snippet, matchStart)` atau `None`
/// bila `term` tak ada di konten (dihitung case-insensitive ala
/// `content.toLowerCase().indexOf(term.toLowerCase())`).
fn build_snippet(content: &str, term: &str) -> Option<(String, usize)> {
    let lc_content = content.to_lowercase();
    let lc_term = term.to_lowercase();
    let byte = lc_content.find(&lc_term)?;
    // Index UTF-16 pada string lowercase (JS mengembalikan index UTF-16).
    let index = lc_content[..byte].encode_utf16().count();

    let len = utf16_len(content);
    let term_len = utf16_len(term); // `term.length` — string ASLI
    let start = index.saturating_sub(SNIPPET_PAD);
    let end = (index + term_len + SNIPPET_PAD).min(len);

    let body = slice_utf16_range(content, start, end);
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('\u{2026}'); // "…"
    }
    snippet.push_str(&body);
    if end < len {
        snippet.push('\u{2026}');
    }
    // `index - start + (start > 0 ? 1 : 0)` — penyesuaian awalan ellipsis.
    let match_start = index - start + usize::from(start > 0);
    Some((snippet, match_start))
}

/// `a.localeCompare(b)` — pendekatan: bandingkan case-insensitive dulu
/// (huruf dasar, ala bobot primer ICU), lalu urutan byte mentah
/// (huruf besar sebelum kecil, ala bobot tersier).
fn js_locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.as_bytes().cmp(b.as_bytes()))
}

/// Hasil satu baris `merged` sebelum sort/slice.
struct Entry {
    value: Value,
    match_type: &'static str,
    name: String,
}

#[utoipa::path(
    get,
    path = "/api/search",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn search(
    State(state): State<AppState>,
    Extension(_user): Extension<AuthUser>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let raw = q.q.unwrap_or_default();
    if utf16_len(raw.trim()) < 2 {
        return Ok(Json(
            json!({ "success": true, "data": { "files": [], "folders": [] } }),
        ));
    }
    let term = raw.trim();
    let pattern = format!("%{term}%");

    let fail = || ApiError::internal_leaky("Internal server error");

    // 1. Cocok nama — hasil utama (Promise.all lama → urutan tak berpengaruh).
    let name_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" \
         WHERE \"ownerId\" = $1 AND \"isTrashed\" = false AND \"name\" ILIKE $2 \
         ORDER BY \"name\" ASC \
         LIMIT 20"
    } else {
        "SELECT * FROM File \
         WHERE ownerId = ? AND isTrashed = 0 AND name LIKE ? \
         ORDER BY name ASC \
         LIMIT 20"
    })
    .bind(&_user.id)
    .bind(&pattern)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "search: name");
        fail()
    })?;

    // 2. Cocok konten via indeks (tak pernah scan isi berkas).
    let content_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"File\".*, \"FileContentIndex\".\"content\" AS \"idxContent\" \
         FROM \"FileContentIndex\" \
         JOIN \"File\" ON \"File\".\"id\" = \"FileContentIndex\".\"fileId\" \
         WHERE \"File\".\"ownerId\" = $1 AND \"File\".\"isTrashed\" = false \
           AND \"FileContentIndex\".\"content\" ILIKE $2 \
         LIMIT 20"
    } else {
        "SELECT File.*, FileContentIndex.content AS idxContent \
         FROM FileContentIndex \
         JOIN File ON File.id = FileContentIndex.fileId \
         WHERE File.ownerId = ? AND File.isTrashed = 0 \
           AND FileContentIndex.content LIKE ? \
         LIMIT 20"
    })
    .bind(&_user.id)
    .bind(&pattern)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "search: content");
        fail()
    })?;

    // 3. Folder — quirk lama: tanpa filter isTrashed.
    let folder_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"Folder\" \
         WHERE \"ownerId\" = $1 AND \"name\" ILIKE $2 \
         ORDER BY \"name\" ASC \
         LIMIT 20"
    } else {
        "SELECT * FROM Folder \
         WHERE ownerId = ? AND name LIKE ? \
         ORDER BY name ASC \
         LIMIT 20"
    })
    .bind(&_user.id)
    .bind(&pattern)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "search: folders");
        fail()
    })?;

    // Merge: cocok-nama dulu (matchType "name"), cocok-konten menyusul
    // bila id belum ada — snippet + posisi highlight.
    let mut merged: Vec<Entry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for row in &name_rows {
        let id: String = row.get("id");
        let name: String = row.get("name");
        let mut v = file_json(row);
        if let Some(o) = v.as_object_mut() {
            o.insert("matchType".into(), json!("name"));
        }
        seen.insert(id);
        merged.push(Entry {
            value: v,
            match_type: "name",
            name,
        });
    }
    for row in &content_rows {
        let id: String = row.get("id");
        if seen.contains(&id) {
            continue;
        }
        let name: String = row.get("name");
        let content: String = row.get::<String, _>("idxContent");
        let (snippet, match_start) = build_snippet(&content, term)
            .unwrap_or_else(|| (slice_utf16_range(&content, 0, 120), 0));
        let mut v = file_json(row);
        if let Some(o) = v.as_object_mut() {
            o.insert("matchType".into(), json!("content"));
            o.insert("snippet".into(), json!(snippet));
            o.insert("matchStart".into(), json!(match_start));
        }
        seen.insert(id.clone());
        merged.push(Entry {
            value: v,
            match_type: "content",
            name,
        });
    }

    // `merged.sort` (stabil, ala V8): cocok-nama dulu, lalu localeCompare.
    merged.sort_by(|a, b| {
        if a.match_type != b.match_type {
            return if a.match_type == "name" {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        js_locale_compare(&a.name, &b.name)
    });
    merged.truncate(MAX_RESULTS);

    // Lokasi: seluruh folder pemilik → jalur per folderId hasil.
    let mut folder_path: HashMap<String, String> = HashMap::new();
    let needed: HashSet<String> = merged
        .iter()
        .filter_map(|e| e.value.get("folderId").and_then(Value::as_str))
        .map(String::from)
        .collect();
    if !needed.is_empty() {
        let all = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"parentId\" FROM \"Folder\" WHERE \"ownerId\" = $1"
        } else {
            "SELECT id, name, parentId FROM Folder WHERE ownerId = ?"
        })
        .bind(&_user.id)
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "search: folder paths");
            fail()
        })?;
        let mut by_id: HashMap<String, (String, Option<String>)> = HashMap::new();
        for r in &all {
            by_id.insert(
                r.get::<String, _>("id"),
                (
                    r.get::<String, _>("name"),
                    r.get::<Option<String>, _>("parentId"),
                ),
            );
        }
        for id in &needed {
            folder_path.insert(id.clone(), build_path(id, &by_id));
        }
    }

    let mut files: Vec<Value> = merged
        .into_iter()
        .map(|mut e| {
            let location = match e.value.get("folderId").and_then(Value::as_str) {
                Some(fid) => folder_path
                    .get(fid)
                    .cloned()
                    .unwrap_or_else(|| "My Drive".into()),
                None => "My Drive".into(),
            };
            if let Some(o) = e.value.as_object_mut() {
                o.insert("location".into(), json!(location));
            }
            e.value
        })
        .collect();

    let mut folders: Vec<Value> = folder_rows.iter().map(folder_json).collect();
    crate::files::routes::share::attach_share_marks(&state, &_user.id, &mut files, &mut folders)
        .await?;

    Ok(Json(
        json!({ "success": true, "data": { "files": files, "folders": folders } }),
    ))
}

/// `buildPath(folderId)` — naik ke akar dengan set anti-loop, bagian
/// digabung `"/"`, kosong → `"My Drive"`.
fn build_path(folder_id: &str, by_id: &HashMap<String, (String, Option<String>)>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current: Option<String> = Some(folder_id.to_string());
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(id) = current {
        if visited.contains(&id) {
            break;
        }
        let Some((name, parent)) = by_id.get(&id) else {
            break;
        };
        visited.insert(id);
        parts.insert(0, name.clone());
        current = parent.clone();
    }
    if parts.is_empty() {
        "My Drive".into()
    } else {
        parts.join("/")
    }
}
