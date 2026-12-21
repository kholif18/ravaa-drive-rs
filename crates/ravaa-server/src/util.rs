//! Pembuat ID dengan bentuk Prisma `cuid()` (25 char: `c` + 24 base36).
//!
//! Prisma menghasilkan cuid di client saat insert; tidak ada kode yang
//! mem-validasi struktur internalnya — yang penting unik dan string.
//! Format kita: `c` + 8 char waktu (ms, base36) + 16 char random base36,
//! sehingga tampil identik dengan baris lama saat di-debug.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU32 = AtomicU32::new(0);

const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn base36(mut n: u128, out: &mut String) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 16];
    let mut i = 16;
    while n > 0 {
        i -= 1;
        buf[i] = ALPHABET[(n % 36) as usize];
        n /= 36;
    }
    // buf hanya berisi byte ALPHABET (ASCII) → selalu valid UTF-8.
    out.push_str(std::str::from_utf8(&buf[i..]).unwrap_or_default());
}

fn rand_part(len: usize) -> String {
    use rand::RngCore;
    let mut s = String::with_capacity(len);
    // 6 bit acak → ambil mod 36 (bias kecil tidak masalah untuk unique id)
    let mut buf = [0u8; 32];
    rand::rng().fill_bytes(&mut buf);
    for b in buf.iter().cycle().take(len) {
        s.push(ALPHABET[(*b as usize) % 36] as char);
    }
    s
}

/// ID baru berbentuk cuid, unik secara praktis (waktu + counter + random).
pub fn new_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed) as u128;

    let mut out = String::with_capacity(25);
    out.push('c');
    let mut t = String::new();
    base36(ms, &mut t);
    // timestamp 8 char (pad kiri dengan '0' bila kurang — aman sampai lama)
    if t.len() >= 8 {
        out.push_str(&t[t.len() - 8..]);
    } else {
        out.push_str(&"0".repeat(8 - t.len()));
        out.push_str(&t);
    }
    // counter 4 char
    let mut c = String::new();
    base36(counter % 36u128.pow(4), &mut c);
    for _ in c.len()..4 {
        out.push('0');
    }
    out.push_str(&c);
    // random 12 char → total 25
    out.push_str(&rand_part(12));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn shape_matches_cuid() {
        let id = new_id();
        assert_eq!(id.len(), 25, "{id}");
        assert!(id.starts_with('c'), "{id}");
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
        assert!(
            id[1..]
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
            "{id}"
        );
    }

    #[test]
    fn unique_under_burst() {
        let ids: HashSet<String> = (0..50_000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 50_000);
    }
}
