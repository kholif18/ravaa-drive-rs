//! Serialisasi baris `File`/`Folder` → JSON — bentuk identik output Prisma
//! lama setelah `sanitizeBigInt`:
//! - `fileSize` (BigInt) → string desimal
//! - `createdAt`/`updatedAt` (DateTime) → string ISO-8601
//! - urutan kunci = urutan deklarasi kolom di schema.prisma
//!
//! Prisma menyimpan DateTime sebagai TEXT format campur; kita konversi ke
//! ISO standar saat dibaca (parse_dt) sehingga JSON selalu ISO — browser
//! `new Date(...)` menerima keduanya.

use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::db::parse_dt;

pub(crate) fn dt_to_iso(raw: &str) -> String {
    match parse_dt(raw) {
        // Prisma serialize DateTime via `toISOString()` — selalu UTC dengan
        // `Z` dan 3 digit milidetik (`...T13:00:00.000Z`), bukan `+00:00`.
        Some(dt) => dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        // format tak dikenal → teruskan apa adanya (jangan pernah panic di response)
        None => raw.to_string(),
    }
}

/// Baris File → objek JSON (kolom File saja, tanpa relasi).
pub fn file_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>("id")));
    o.insert("name".into(), json!(row.get::<String, _>("name")));
    o.insert(
        "folderId".into(),
        row.get::<Option<String>, _>("folderId")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>("ownerId")));
    o.insert("filePath".into(), json!(row.get::<String, _>("filePath")));
    o.insert(
        "storageLocation".into(),
        row.get::<Option<String>, _>("storageLocation")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("mimeType".into(), json!(row.get::<String, _>("mimeType")));
    // BigInt → string (mirror sanitizeBigInt)
    o.insert(
        "fileSize".into(),
        json!(row.get::<i64, _>("fileSize").to_string()),
    );
    o.insert("isStarred".into(), json!(row.get::<bool, _>("isStarred")));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>("isTrashed")));
    o.insert(
        "contentHash".into(),
        row.get::<Option<String>, _>("contentHash")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("createdAt"))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("updatedAt"))),
    );
    Value::Object(o)
}

/// Baris `FileVersion` → objek JSON (urutan kolom schema; BigInt → string).
pub fn version_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": row.get::<String, _>("id"),
        "fileId": row.get::<String, _>("fileId"),
        "filePath": row.get::<String, _>("filePath"),
        "storageLocation": row.get::<Option<String>, _>("storageLocation")
            .map_or(Value::Null, |v| json!(v)),
        "fileSize": row.get::<i64, _>("fileSize").to_string(),
        "mimeType": row.get::<String, _>("mimeType"),
        "createdAt": dt_to_iso(&row.get::<String, _>("createdAt")),
    })
}

/// Baris Folder → objek JSON (kolom Folder saja).
pub fn folder_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>("id")));
    o.insert("name".into(), json!(row.get::<String, _>("name")));
    o.insert(
        "parentId".into(),
        row.get::<Option<String>, _>("parentId")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>("ownerId")));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>("isTrashed")));
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("createdAt"))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("updatedAt"))),
    );
    Value::Object(o)
}

/// Tambahkan `_count: { files, children }` (dipakai listing folder & trash).
pub fn with_count(mut folder: Value, files: i64, children: i64) -> Value {
    if let Value::Object(o) = &mut folder {
        o.insert(
            "_count".into(),
            json!({ "files": files, "children": children }),
        );
    }
    folder
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqliteRow;

    async fn row() -> SqliteRow {
        // Baris sintetis dengan skema File persis seperti di 0001_init.sql.
        let opts = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(":memory:")
            .create_if_missing(true);
        // DB :memory: melekat per-koneksi → semua query harus di satu
        // koneksi yang sama.
        let pool: sqlx::SqlitePool = sqlx::pool::PoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        {
            sqlx::query(
                "CREATE TABLE t (id TEXT, name TEXT, folderId TEXT, ownerId TEXT, filePath TEXT, \
                 storageLocation TEXT, mimeType TEXT, fileSize INTEGER, isStarred INTEGER, \
                 isTrashed INTEGER, contentHash TEXT, createdAt TEXT, updatedAt TEXT)",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO t VALUES ('c1','doc.txt',NULL,'u1','u1/1_doc.txt',NULL,'text/plain',\
                 1234,1,0,NULL,'2026-01-02T03:04:05.678+00:00','2026-01-02 03:04:05')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("SELECT * FROM t")
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    }

    #[tokio::test]
    async fn file_row_shape_matches_prisma() {
        let v = file_json(&row().await);
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "id",
                "name",
                "folderId",
                "ownerId",
                "filePath",
                "storageLocation",
                "mimeType",
                "fileSize",
                "isStarred",
                "isTrashed",
                "contentHash",
                "createdAt",
                "updatedAt"
            ],
            "urutan kunci harus = urutan kolom schema.prisma"
        );
        // BigInt → string
        assert_eq!(v["fileSize"], json!("1234"));
        assert_eq!(v["folderId"], Value::Null);
        assert_eq!(v["isStarred"], json!(true));
        // datetime campur → dua-duanya jadi ISO ala Prisma (Z, ms 3 digit)
        assert_eq!(v["createdAt"], json!("2026-01-02T03:04:05.678Z"));
        assert_eq!(v["updatedAt"], json!("2026-01-02T03:04:05.000Z"));
    }

    #[test]
    fn unknown_datetime_passed_through() {
        assert_eq!(dt_to_iso("bukan-tanggal"), "bukan-tanggal");
    }
}
