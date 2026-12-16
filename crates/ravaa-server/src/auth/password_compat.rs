//! Kompatibilitas hash password: bcryptjs (Node) lama ↔ bcrypt (Rust).

/// Hash dibuat oleh `bcryptjs` (Node, cost 12) — dipakai repo Next.js lama.
/// Fixtures dikunci agar perubahan dep tidak diam-diam memutus verifikasi
/// hash pengguna yang sudah ada di database produksi.
const BCRYPTJS_HASH: &str = "$2b$12$xeKw3nWrPqhZvvQEU1FOKeAtZ6nAFl9dnILIPyrB6RmilUNhDH95q";
const BCRYPTJS_HASH_2A: &str = "$2a$12$xeKw3nWrPqhZvvQEU1FOKeAtZ6nAFl9dnILIPyrB6RmilUNhDH95q";

#[test]
fn verifies_bcryptjs_hash() {
    assert!(
        bcrypt::verify("rahasia123", BCRYPTJS_HASH).expect("hash valid harus bisa diverifikasi")
    );
    assert!(!bcrypt::verify("salah", BCRYPTJS_HASH).unwrap_or(true));
}

#[test]
fn verifies_legacy_2a_prefix() {
    // bcryptjs versi lama (dan bcryptjs cost-12 default lama) menulis $2a$.
    // Algoritmanya identik — crate harus menerima prefix ini.
    assert!(
        bcrypt::verify("rahasia123", BCRYPTJS_HASH_2A).expect("hash $2a$ harus bisa diverifikasi")
    );
}
