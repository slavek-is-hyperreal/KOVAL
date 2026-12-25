//! The form and the signature of a sign-in token (RFC 7515, RFC 7519), over
//! `ring`. One provider signs with one algorithm, which the mapping names; the
//! token's own `alg` must be equal to it and is never a choice (RFC 8725, 3.1).
//! Which claims are good is not decided here but in `oidc`.

use crate::rolemap::Algorithm;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use ring::signature::{RsaPublicKeyComponents, UnparsedPublicKey, ECDSA_P384_SHA384_FIXED, RSA_PKCS1_2048_8192_SHA256};
use serde::de::{Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{Map, Value};

/// RFC 7518, 3.3: at least 2048 bits. `ring` rounds the length up to whole
/// bytes, so it would take 2041; and it reads no more than 8192.
const RSA_BITS: std::ops::RangeInclusive<usize> = 2048..=8192;

/// A value in which no object has a name twice, at any depth (RFC 7519, 4):
/// otherwise two readers of one token could see two different ones.
struct Once(Value);

impl<'de> Deserialize<'de> for Once {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Once, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Once;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_unit<E>(self) -> Result<Once, E> {
                Ok(Once(Value::Null))
            }
            fn visit_bool<E>(self, v: bool) -> Result<Once, E> {
                Ok(Once(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Once, E> {
                Ok(Once(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Once, E> {
                Ok(Once(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Once, E> {
                Ok(Once(v.into()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Once, E> {
                Ok(Once(v.into()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Once, A::Error> {
                let mut out = Vec::new();
                while let Some(Once(v)) = items.next_element()? {
                    out.push(v);
                }
                Ok(Once(out.into()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Once, A::Error> {
                let mut out = Map::new();
                while let Some((name, Once(value))) = fields.next_entry::<String, Once>()? {
                    if out.insert(name, value).is_some() {
                        return Err(A::Error::custom("a name stands twice"));
                    }
                }
                Ok(Once(out.into()))
            }
        }
        d.deserialize_any(Any)
    }
}

fn object(part: &str) -> Option<Map<String, Value>> {
    match serde_json::from_slice(&B64.decode(part).ok()?).ok()? {
        Once(Value::Object(fields)) => Some(fields),
        _ => None,
    }
}

/// What the header says. Nothing in it is trusted before the signature is checked,
/// and a key that a header brings along is never looked at.
#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    pub alg: String,
    pub kid: Option<String>,
    pub typ: Option<String>,
}

/// The header of a token of three parts, or `None` if it is none.
pub fn header(token: &str) -> Option<Header> {
    let (signed, _) = token.rsplit_once('.')?;
    let (first, claims) = signed.split_once('.')?;
    if claims.contains('.') {
        return None;
    }
    let mut fields = object(first)?;
    // Extensions that must be understood: there is none here (RFC 7515, 4.1.11).
    if fields.contains_key("crit") {
        return None;
    }
    let mut text = |name: &str| match fields.remove(name) {
        None => Some(None),
        Some(Value::String(s)) => Some(Some(s)),
        Some(_) => None,
    };
    Some(Header { alg: text("alg")??, kid: text("kid")?, typ: text("typ")? })
}

/// One key of a provider's list (RFC 7517).
#[derive(Deserialize, Debug)]
pub struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    /// The other way to say what a key is for (RFC 7517, 4.3).
    key_ops: Option<Vec<String>>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

/// A key that checks signatures of one algorithm and no other.
#[derive(Clone, Debug)]
pub enum Key {
    /// The point, uncompressed.
    Es384(Vec<u8>),
    Rs256 { n: Vec<u8>, e: Vec<u8> },
}

/// A number without the zeros in front of it.
fn number(field: &Option<String>) -> Option<Vec<u8>> {
    let bytes = B64.decode(field.as_deref()?).ok()?;
    let first = bytes.iter().position(|b| *b != 0)?;
    Some(bytes[first..].to_vec())
}

fn bits(n: &[u8]) -> usize {
    n.first().map_or(0, |b| n.len() * 8 - b.leading_zeros() as usize)
}

impl Key {
    /// The key with its `kid`, if it is one for `algorithm`: the kind, the curve
    /// or the length, and what the list says about it must all fit.
    pub fn from_jwk(j: &Jwk, algorithm: Algorithm) -> Option<(String, Key)> {
        let kid = j.kid.clone()?;
        if j.use_.as_deref().is_some_and(|u| u != "sig") || j.alg.as_deref().is_some_and(|a| a != algorithm.name()) {
            return None;
        }
        if j.key_ops.as_ref().is_some_and(|ops| !ops.iter().any(|o| o == "verify")) {
            return None;
        }
        let key = match algorithm {
            Algorithm::Es384 => {
                if j.kty != "EC" || j.crv.as_deref() != Some("P-384") {
                    return None;
                }
                let mut point = vec![4];
                for c in [&j.x, &j.y] {
                    point.extend(B64.decode(c.as_deref()?).ok().filter(|c| c.len() == 48)?);
                }
                Key::Es384(point)
            }
            Algorithm::Rs256 => {
                if j.kty != "RSA" {
                    return None;
                }
                let (n, e) = (number(&j.n)?, number(&j.e)?);
                // FIPS 186-5, A.1.1: the exponent is odd and above 2^16.
                let good_exponent = (17..=33).contains(&bits(&e)) && e.last().is_some_and(|b| b % 2 == 1);
                if !RSA_BITS.contains(&bits(&n)) || !good_exponent {
                    return None;
                }
                Key::Rs256 { n, e }
            }
        };
        Some((kid, key))
    }

    fn verifies(&self, signed: &[u8], signature: &[u8]) -> bool {
        match self {
            Key::Es384(point) => UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, point).verify(signed, signature),
            Key::Rs256 { n, e } => RsaPublicKeyComponents { n, e }.verify(&RSA_PKCS1_2048_8192_SHA256, signed, signature),
        }
        .is_ok()
    }
}

/// The claims of `token` once its signature by `key` is good.
pub fn claims(token: &str, key: &Key) -> Result<Map<String, Value>, &'static str> {
    let (signed, signature) = token.rsplit_once('.').ok_or("malformed token")?;
    let signature = B64.decode(signature).map_err(|_| "invalid token")?;
    if !key.verifies(signed.as_bytes(), &signature) {
        return Err("bad signature");
    }
    signed.split_once('.').and_then(|(_, claims)| object(claims)).ok_or("invalid token")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(v: Value, algorithm: Algorithm) -> Option<Key> {
        Key::from_jwk(&serde_json::from_value(v).unwrap(), algorithm).map(|k| k.1)
    }

    #[test]
    fn for_es384_only_p384_keys_are_taken() {
        let c = B64.encode([7u8; 48]);
        let good = json!({"kty": "EC", "crv": "P-384", "kid": "e", "alg": "ES384", "use": "sig", "x": c, "y": c});
        let with = |name: &str, v: Value| {
            let mut j = good.clone();
            j[name] = v;
            key(j, Algorithm::Es384)
        };
        assert!(key(good.clone(), Algorithm::Es384).is_some());
        assert!(with("alg", Value::Null).is_some() && with("use", Value::Null).is_some(), "both may be missing");
        for (name, bad) in [
            ("kid", Value::Null),
            ("crv", json!("P-256")),
            ("crv", Value::Null),
            ("kty", json!("OKP")),
            ("kty", json!("RSA")),
            ("alg", json!("ES256")),
            ("alg", json!("RS256")),
            ("use", json!("enc")),
            ("x", json!(B64.encode([7u8; 47]))),
            ("y", json!(B64.encode([7u8; 49]))),
            ("y", Value::Null),
        ] {
            assert!(with(name, bad.clone()).is_none(), "{name}: {bad}");
        }
        assert!(key(good, Algorithm::Rs256).is_none());
    }

    #[test]
    fn for_rs256_only_rsa_keys_of_2048_bits_or_more_are_taken() {
        // Of `bits` bits, odd.
        let modulus = |bits: usize| {
            let mut n = vec![0xffu8; bits.div_ceil(8)];
            n[0] = 0xff >> (n.len() * 8 - bits);
            n
        };
        let good = json!({"kty": "RSA", "kid": "r", "alg": "RS256", "use": "sig", "n": B64.encode(modulus(2048)), "e": "AQAB"});
        let with = |name: &str, v: Value| {
            let mut j = good.clone();
            j[name] = v;
            key(j, Algorithm::Rs256)
        };
        assert!(key(good.clone(), Algorithm::Rs256).is_some());
        assert!(with("key_ops", json!(["verify"])).is_some());
        // Microsoft's list names no `alg`.
        assert!(with("alg", Value::Null).is_some());
        for (bits, taken) in [(1024, false), (2040, false), (2041, false), (2047, false), (2049, true), (3072, true), (4096, true), (8192, true), (8193, false)] {
            assert_eq!(with("n", json!(B64.encode(modulus(bits)))).is_some(), taken, "{bits} bits");
        }
        // A zero in front, as some libraries write it, is not counted.
        assert!(with("n", json!(B64.encode([&[0u8][..], &modulus(2048)].concat()))).is_some());
        assert!(with("n", json!(B64.encode([&[0u8][..], &modulus(2047)].concat()))).is_none());
        for (name, bad) in [
            ("kid", Value::Null),
            ("kty", json!("EC")),
            ("alg", json!("RS512")),
            ("alg", json!("PS256")),
            ("alg", json!("ES384")),
            ("use", json!("enc")),
            ("key_ops", json!(["encrypt"])),
            ("key_ops", json!([])),
            ("e", json!("Aw")),
            ("e", json!("AQAA")),
            ("e", json!("")),
            ("e", Value::Null),
            ("n", Value::Null),
            ("n", json!("")),
        ] {
            assert!(with(name, bad.clone()).is_none(), "{name}: {bad}");
        }
        assert!(key(good, Algorithm::Es384).is_none());
    }
}
