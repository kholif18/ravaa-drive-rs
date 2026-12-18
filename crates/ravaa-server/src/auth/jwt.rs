//! JWT sesi (HS256, claim `id`/`email`/`role`, 7 hari) — format identik dengan
//! `lib/auth.ts` (jose) lama sehingga sesi lintas-migrasi tetap valid.

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

const SESSION_TTL_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Serialize, Deserialize)]
pub struct DriveClaims {
    pub id: String,
    pub email: String,
    pub role: String,
    /// issued-at (detik sejak epoch)
    pub iat: u64,
    /// expiration (detik sejak epoch)
    pub exp: u64,
}

pub fn encoding_key(secret: &[u8]) -> EncodingKey {
    EncodingKey::from_secret(secret).expect("valid secret")
}

pub fn decoding_key(secret: &[u8]) -> DecodingKey {
    DecodingKey::from_secret(secret).expect("valid secret")
}

pub fn sign(secret: &[u8], id: &str, email: &str, role: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock before epoch")
        .as_secs();
    let claims = DriveClaims {
        id: id.to_string(),
        email: email.to_string(),
        role: role.to_string(),
        iat: now,
        exp: now + SESSION_TTL_SECS,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &encoding_key(secret),
    )
    .expect("JWT sign tidak bisa gagal (HS256)")
}

pub fn verify(secret: &[u8], token: &str) -> Option<DriveClaims> {
    let mut validation = Validation::new(Algorithm::HS256);
    // Token lama (jose) juga punya iat — wajib ada, cegah token tanpa expiry.
    validation.required_spec_claims.insert("exp".to_string());
    decode::<DriveClaims>(token, &decoding_key(secret), &validation)
        .ok()
        .map(|d| d.claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let secret = b"test-secret-test-secret-test-secret";
        let token = sign(secret, "u1", "a@b.c", "admin");
        let claims = verify(secret, &token).expect("valid");
        assert_eq!(claims.id, "u1");
        assert_eq!(claims.email, "a@b.c");
        assert_eq!(claims.role, "admin");
    }

    #[test]
    fn wrong_secret_rejected() {
        let token = sign(
            b"secret-a-secret-a-secret-a-secret-a",
            "u1",
            "a@b.c",
            "user",
        );
        assert!(verify(b"secret-b-secret-b-secret-b-secret-b", &token).is_none());
    }

    #[test]
    fn expired_rejected() {
        let secret = b"test-secret-test-secret-test-secret";
        let expired = DriveClaims {
            id: "u1".into(),
            email: "a@b.c".into(),
            role: "user".into(),
            iat: 1,
            exp: 2,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &expired,
            &crate::auth::jwt::encoding_key(secret),
        )
        .unwrap();
        assert!(verify(secret, &token).is_none());
    }
}
