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

use chrono::{DateTime, Utc};

use crate::db::parse_dt;

/// `DateTime<Utc>` → string ISO ala Prisma (`...T13:00:00.000Z`).
/// Satu-satunya tempat format ini ditulis — jangan format inline di tempat lain.
pub(crate) fn pg_dt_str(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub(crate) fn dt_to_iso(raw: &str) -> String {
    match parse_dt(raw) {
        // Prisma serialize DateTime via `toISOString()` — selalu UTC dengan
        // `Z` dan 3 digit milidetik, bukan `+00:00`.
        Some(dt) => pg_dt_str(dt),
        // format tak dikenal → teruskan apa adanya (jangan pernah panic di response)
        None => raw.to_string(),
    }
}

/// Baris File → objek JSON (kolom File saja, tanpa relasi).
/// File columns: 0=id, 1=name, 2=folderId, 3=ownerId, 4=filePath, 5=storageLocation,
/// 6=mimeType, 7=fileSize, 8=isStarred, 9=isTrashed, 10=contentHash, 11=createdAt, 12=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub fn file_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("name".into(), json!(row.get::<String, _>(1)));
    o.insert(
        "folderId".into(),
        row.get::<Option<String>, _>(2)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>(3)));
    o.insert("filePath".into(), json!(row.get::<String, _>(4)));
    o.insert(
        "storageLocation".into(),
        row.get::<Option<String>, _>(5)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("mimeType".into(), json!(row.get::<String, _>(6)));
    // BigInt → string (mirror sanitizeBigInt)
    o.insert("fileSize".into(), json!(row.get::<i64, _>(7).to_string()));
    o.insert("isStarred".into(), json!(row.get::<bool, _>(8)));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>(9)));
    o.insert(
        "contentHash".into(),
        row.get::<Option<String>, _>(10)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(11))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(12))),
    );
    Value::Object(o)
}

#[cfg(feature = "postgres")]
pub fn file_json(row: &sqlx::postgres::PgRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("name".into(), json!(row.get::<String, _>(1)));
    o.insert(
        "folderId".into(),
        row.get::<Option<String>, _>(2)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>(3)));
    o.insert("filePath".into(), json!(row.get::<String, _>(4)));
    o.insert(
        "storageLocation".into(),
        row.get::<Option<String>, _>(5)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("mimeType".into(), json!(row.get::<String, _>(6)));
    // BigInt → string (mirror sanitizeBigInt)
    o.insert("fileSize".into(), json!(row.get::<i64, _>(7).to_string()));
    o.insert("isStarred".into(), json!(row.get::<bool, _>(8)));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>(9)));
    o.insert(
        "contentHash".into(),
        row.get::<Option<String>, _>(10)
            .map_or(Value::Null, |v| json!(v)),
    );
    let created_at: DateTime<Utc> = row.get(11);
    let updated_at: DateTime<Utc> = row.get(12);
    o.insert("createdAt".into(), json!(pg_dt_str(created_at)));
    o.insert("updatedAt".into(), json!(pg_dt_str(updated_at)));
    Value::Object(o)
}

/// Baris `FileVersion` → objek JSON (urutan kolom schema; BigInt → string).
/// FileVersion columns: 0=id, 1=fileId, 2=filePath, 3=storageLocation, 4=fileSize, 5=mimeType, 6=createdAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub fn version_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": row.get::<String, _>(0),
        "fileId": row.get::<String, _>(1),
        "filePath": row.get::<String, _>(2),
        "storageLocation": row.get::<Option<String>, _>(3).map_or(Value::Null, |v| json!(v)),
        "fileSize": row.get::<i64, _>(4).to_string(),
        "mimeType": row.get::<String, _>(5),
        "createdAt": dt_to_iso(&row.get::<String, _>(6)),
    })
}

#[cfg(feature = "postgres")]
pub fn version_json(row: &sqlx::postgres::PgRow) -> Value {
    let created_at: DateTime<Utc> = row.get(6);
    json!({
        "id": row.get::<String, _>(0),
        "fileId": row.get::<String, _>(1),
        "filePath": row.get::<String, _>(2),
        "storageLocation": row.get::<Option<String>, _>(3).map_or(Value::Null, |v| json!(v)),
        "fileSize": row.get::<i64, _>(4).to_string(),
        "mimeType": row.get::<String, _>(5),
        "createdAt": pg_dt_str(created_at),
    })
}

/// Baris Folder → objek JSON (kolom Folder saja).
/// Folder columns: 0=id, 1=name, 2=parentId, 3=ownerId, 4=isTrashed, 5=createdAt, 6=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub fn folder_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("name".into(), json!(row.get::<String, _>(1)));
    o.insert(
        "parentId".into(),
        row.get::<Option<String>, _>(2)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>(3)));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>(4)));
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(5))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(6))),
    );
    Value::Object(o)
}

#[cfg(feature = "postgres")]
pub fn folder_json(row: &sqlx::postgres::PgRow) -> Value {
    let mut o = Map::new();
    let created_at: DateTime<Utc> = row.get(5);
    let updated_at: DateTime<Utc> = row.get(6);
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("name".into(), json!(row.get::<String, _>(1)));
    o.insert(
        "parentId".into(),
        row.get::<Option<String>, _>(2)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("ownerId".into(), json!(row.get::<String, _>(3)));
    o.insert("isTrashed".into(), json!(row.get::<bool, _>(4)));
    o.insert("createdAt".into(), json!(pg_dt_str(created_at)));
    o.insert("updatedAt".into(), json!(pg_dt_str(updated_at)));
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

#[cfg(all(test, not(feature = "postgres")))]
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
