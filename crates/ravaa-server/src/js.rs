//! Koersi nilai JSON ke perilaku JavaScript — `String()`, `Boolean()`,
//! `Number()`, dan `.slice()` pada string UTF-16.
//!
//! Cermin dari util lama di Next.js. Sebelumnya tiap modul meng-copy helper
//! ini sendiri; sekarang satu tempat supaya semantiknya konsisten.

use serde_json::Value;

use crate::error::{ApiError, ApiResult};

/// `Boolean(x)` — falsy: `null`/`false`/`0`/`""`/NaN; array & object selalu
/// truthy (termasuk `[]`).
pub fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `Boolean(x)` untuk field opsional — `None` (tidak dikirim) = falsy.
pub fn truthy(v: Option<&Value>) -> bool {
    v.map(js_truthy).unwrap_or(false)
}

/// `String(x)` ala JS — bilangan bulat tanpa notasi ilmiah (`5.0` → `"5"`),
/// array di-join koma (`[1, 2]` → `"1,2"`), object → `"[object Object]"`.
pub fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.fract() == 0.0 && f.abs() < 1e21 {
                    format!("{}", f as i64)
                } else {
                    format!("{f}")
                }
            }
        }
        Value::Array(a) => a.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `String(x || fallback)` — fallback dipakai bila `x` falsy.
pub fn js_string_or(v: Option<&Value>, fallback: &str) -> String {
    match v {
        Some(val) if truthy(v) => js_string(val),
        _ => fallback.to_string(),
    }
}

/// `String(x)` pada field yang wajib string (Prisma validation → 500 lama).
pub fn js_string_strict(v: Option<&Value>) -> ApiResult<String> {
    match v {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(ApiError::internal_leaky("Internal Server Error")),
    }
}

/// `Number(x)` ala JS — `None` = NaN.
pub fn js_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return Some(0.0); // Number("") === 0
            }
            // JS Number(): desimal + notasi ilmiah; "0x.." sengaja tak
            // didukung (tak dipakai FE lama).
            t.parse::<f64>().ok()
        }
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Null => Some(0.0), // Number(null) === 0
        _ => None,                // array/object → NaN
    }
}

/// `BigInt(Math.round(x))` ala JS — `Err` = pesan RangeError (→ 500).
pub fn js_round_bigint(v: &Value) -> Result<i64, String> {
    let n = js_number(v).ok_or_else(|| "Cannot convert NaN to a BigInt".to_string())?;
    if n.is_nan() {
        return Err("Cannot convert NaN to a BigInt".to_string());
    }
    if n.is_infinite() {
        return Err("Cannot convert Infinity to a BigInt".to_string());
    }
    // Math.round = floor(x + 0.5); BigInt() membulatkan ke nol — setelah
    // Math.round hasilnya selalu integer (kecuali di luar rentang).
    let r = (n + 0.5).floor();
    if r.abs() >= 9.223372036854776e18 {
        return Err("Number is too large".to_string());
    }
    Ok(r as i64)
}

/// `.slice(0, end)` pada string JS — potong per unit UTF-16, tanpa memecah
/// pasangan surrogate.
pub fn slice_utf16(s: &str, end: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in s.chars() {
        let w = c.len_utf16();
        if units + w > end {
            break;
        }
        units += w;
        out.push(c);
    }
    out
}

/// `.slice(start, end)` pada string JS — dipakai highlight pencarian.
pub fn slice_utf16_range(s: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut start = start.min(units.len());
    let mut end = end.min(units.len());
    if start >= end {
        return String::new();
    }
    loop {
        match String::from_utf16(&units[start..end]) {
            Ok(v) => return v,
            Err(_) => {
                // batas jatuh di tengah surrogate pair → mundurkan satu unit
                if end > start {
                    end -= 1;
                } else if start < units.len() {
                    start += 1;
                } else {
                    return s.to_string();
                }
            }
        }
    }
}
