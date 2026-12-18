//! Resolusi nama file — mirror `generateUniqueFileName` (lib/versions.ts)
//! dan logika paksaan ekstensi template di `POST /api/files/create`.

use crate::state::AppState;

/// `generateUniqueFileName(name, folderId, ownerId)`:
/// `name.ext` sudah ada → `name (1).ext`, `name (2).ext`, …
/// Scope: owner + folder yang sama, file **tidak** trashed.
/// `dotIndex > 0` (bukan `>= 0`) → `.gitignore` dianggap tanpa ekstensi.
pub async fn generate_unique_file_name(
    state: &AppState,
    name: &str,
    folder_id: Option<&str>,
    owner_id: &str,
) -> Result<String, sqlx::Error> {
    let dot = name.rfind('.');
    let (base, ext) = match dot {
        Some(d) if d > 0 => (&name[..d], &name[d..]),
        _ => (name, ""),
    };

    let mut candidate = name.to_string();
    let mut i = 1;
    loop {
        let taken = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" \
             WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false \
             LIMIT 1"
        } else {
            "SELECT id FROM File \
             WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 \
             LIMIT 1"
        })
        .bind(&candidate)
        .bind(folder_id)
        .bind(owner_id)
        .fetch_optional(&state.db)
        .await?;
        if taken.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{base} ({i}){ext}");
        i += 1;
    }
}

/// Paksaan ekstensi template (identik kode create lama):
/// - `dot = name.lastIndexOf(".")`; ekstensi dibandingkan huruf kecil;
/// - salah → ganti setelah titik terakhir **hanya bila `dot > 0`**,
///   selain itu tambahkan (`.gitignore` → `.gitignore.docx`);
/// - ekstensi sudah benar → nama apa adanya.
pub fn force_template_extension(name: &str, extension: &str) -> String {
    let dot = name.rfind('.');
    let current_ext = dot
        .map(|d| name[d + 1..].to_lowercase())
        .unwrap_or_default();
    if current_ext == extension {
        return name.to_string();
    }
    match dot {
        Some(d) if d > 0 => format!("{}.{extension}", &name[..d]),
        _ => format!("{name}.{extension}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_extension_rules() {
        assert_eq!(
            force_template_extension("laporan.docx", "docx"),
            "laporan.docx"
        );
        assert_eq!(
            force_template_extension("laporan.txt", "docx"),
            "laporan.docx"
        );
        assert_eq!(force_template_extension("laporan", "docx"), "laporan.docx");
        // dot di posisi 0 → ekstensi ditambahkan, bukan mengganti
        assert_eq!(
            force_template_extension(".gitignore", "docx"),
            ".gitignore.docx"
        );
        // perbandingan case-insensitive
        assert_eq!(
            force_template_extension("Laporan.DOCX", "docx"),
            "Laporan.DOCX"
        );
        // titik di akhir → "a." → dot>0 → "a.docx"
        assert_eq!(force_template_extension("a.", "docx"), "a.docx");
    }

    #[test]
    fn unique_name_split_matches_js() {
        // dotIndex > 0 → base/ext; ".env" dan "README" tanpa ekstensi
        let dot = ".env".rfind('.');
        assert_eq!(
            dot,
            Some(0),
            "dot=0 → dianggap tanpa ekstensi (kondisi d > 0)"
        );
        let dot = "README".rfind('.');
        assert_eq!(dot, None);
    }
}
