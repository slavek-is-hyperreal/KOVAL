//! Canonical JSON: the subset of RFC 8785 (JSON Canonicalization Scheme)
//! that Koval's statements use.
//!
//! - Object members are sorted by their names compared as UTF-16 code units
//!   (RFC 8785 section 3.2.3), explicitly, whatever order `serde_json` keeps.
//! - No whitespace between tokens.
//! - Strings use the shortest escapes of RFC 8785 section 3.2.2.2: `\"`,
//!   `\\`, `\b`, `\f`, `\n`, `\r`, `\t`, other control characters as
//!   `\u00xx` in lower-case hex, everything else as literal UTF-8.
//! - Numbers: integers only, in the range where an IEEE 754 double is exact
//!   (|n| <= 2^53), written in decimal without a sign for zero. A number with
//!   a fraction or exponent is **refused** rather than formatted, so the
//!   ECMAScript number formatting of RFC 8785 is never needed. Koval puts
//!   values that contain floating-point numbers (the hardware profile) into
//!   the statement only as a digest.
//!
//! For inputs inside this subset the output is byte-identical to RFC 8785,
//! so any conforming implementation reproduces it.

use serde_json::Value;

/// Why a value cannot be canonicalised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JcsError {
    /// A number with a fraction, an exponent or beyond 2^53.
    UnsupportedNumber(String),
}

impl std::fmt::Display for JcsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JcsError::UnsupportedNumber(n) => write!(f, "number {n} is outside the canonical JSON subset (integers up to 2^53 only)"),
        }
    }
}

impl std::error::Error for JcsError {}

const MAX_EXACT: u64 = 1 << 53;

/// The canonical bytes of `v`.
pub fn canonicalize(v: &Value) -> Result<Vec<u8>, JcsError> {
    let mut out = Vec::new();
    write(v, &mut out)?;
    Ok(out)
}

/// `v` with every number outside the subset replaced by its decimal text.
/// For metadata whose numbers Koval does not control (for example addresses
/// above 2^53 in a kernel image), so that they cannot prevent signing.
pub fn with_large_numbers_as_text(v: Value) -> Value {
    match v {
        Value::Number(ref n) if canonicalize(&v).is_err() => Value::String(n.to_string()),
        Value::Array(a) => Value::Array(a.into_iter().map(with_large_numbers_as_text).collect()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, x)| (k, with_large_numbers_as_text(x))).collect()),
        other => other,
    }
}

/// Canonical bytes of any serialisable value.
pub fn to_canonical<T: serde::Serialize>(v: &T) -> Result<Vec<u8>, JcsError> {
    let value = serde_json::to_value(v).map_err(|e| JcsError::UnsupportedNumber(e.to_string()))?;
    canonicalize(&value)
}

fn write(v: &Value, out: &mut Vec<u8>) -> Result<(), JcsError> {
    match v {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                if u > MAX_EXACT {
                    return Err(JcsError::UnsupportedNumber(n.to_string()));
                }
                out.extend_from_slice(u.to_string().as_bytes());
            } else if let Some(i) = n.as_i64() {
                if i.unsigned_abs() > MAX_EXACT {
                    return Err(JcsError::UnsupportedNumber(n.to_string()));
                }
                out.extend_from_slice(i.to_string().as_bytes());
            } else {
                return Err(JcsError::UnsupportedNumber(n.to_string()));
            }
        }
        Value::String(s) => write_str(s, out),
        Value::Array(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write(x, out)?;
            }
            out.push(b']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push(b'{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_str(k, out);
                out.push(b':');
                write(&m[k], out)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

fn write_str(s: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for c in s.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\u{08}' => out.extend_from_slice(b"\\b"),
            '\u{0c}' => out.extend_from_slice(b"\\f"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if (c as u32) < 0x20 => out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes()),
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn c(v: Value) -> String {
        String::from_utf8(canonicalize(&v).unwrap()).unwrap()
    }

    #[test]
    fn sorts_keys_and_drops_whitespace() {
        assert_eq!(c(json!({"b": 1, "a": [true, null, "x"], "c": {"z": 0, "y": -3}})), r#"{"a":[true,null,"x"],"b":1,"c":{"y":-3,"z":0}}"#);
    }

    /// RFC 8785 section 3.2.3: sorting compares UTF-16 code units, so a
    /// character above U+FFFF (a surrogate pair, 0xD83D...) sorts before
    /// U+FB33, unlike a comparison by code point.
    #[test]
    fn sorts_by_utf16_code_units() {
        let v = json!({"\u{fb33}": 1, "\u{1f600}": 2, "\u{80}": 3, "1": 4});
        assert_eq!(c(v), "{\"1\":4,\"\u{80}\":3,\"\u{1f600}\":2,\"\u{fb33}\":1}");
    }

    /// RFC 8785 section 3.2.2.2 string escapes.
    #[test]
    fn escapes_like_rfc8785() {
        let v = json!("\u{0}\u{8}\t\n\u{b}\u{c}\r\u{1f}\"\\/\u{7f}é€");
        assert_eq!(c(v), "\"\\u0000\\b\\t\\n\\u000b\\f\\r\\u001f\\\"\\\\/\u{7f}é€\"");
    }

    #[test]
    fn refuses_floats_and_huge_integers() {
        assert!(canonicalize(&json!(1.5)).is_err());
        assert!(canonicalize(&json!({"a": [0.1]})).is_err());
        assert!(canonicalize(&json!(u64::MAX)).is_err());
        assert!(canonicalize(&json!((1u64 << 53) + 1)).is_err());
        assert_eq!(c(json!(1u64 << 53)), "9007199254740992");
        assert_eq!(c(json!(-(1i64 << 53))), "-9007199254740992");
    }

    #[test]
    fn unsupported_numbers_become_text() {
        let v = with_large_numbers_as_text(json!({"a": [u64::MAX, 7], "b": 0.5}));
        assert_eq!(c(v), r#"{"a":["18446744073709551615",7],"b":"0.5"}"#);
    }

    #[test]
    fn output_is_independent_of_input_order() {
        let a: Value = serde_json::from_str(r#"{"x":{"q":1,"p":2},"a":"s"}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{ "a" : "s", "x" : { "p" : 2, "q" : 1 } }"#).unwrap();
        assert_eq!(canonicalize(&a).unwrap(), canonicalize(&b).unwrap());
    }
}
