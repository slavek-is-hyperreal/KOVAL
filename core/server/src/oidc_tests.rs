//! Tests for OIDC verification without Keycloak: a local test IdP generates
//! P-384 (and P-256) keys, serves discovery and JWKS over real HTTP on
//! 127.0.0.1 and mints tokens.

use crate::auth::{self, AuthError, AuthSettings, Need};
use crate::db;
use crate::oidc::*;
use crate::rolemap::Bundle;
use axum::{extract::State, routing::get, Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) struct TestKey {
    kid: String,
    alg: Algorithm,
    pkcs8: Vec<u8>,
    public: Vec<u8>,
}

impl TestKey {
    pub(crate) fn new(kid: &str, p384: bool) -> TestKey {
        let rng = SystemRandom::new();
        let a = if p384 { &ECDSA_P384_SHA384_FIXED_SIGNING } else { &ECDSA_P256_SHA256_FIXED_SIGNING };
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(a, &rng).unwrap().as_ref().to_vec();
        let kp = EcdsaKeyPair::from_pkcs8(a, &pkcs8, &rng).unwrap();
        TestKey {
            kid: kid.into(),
            alg: if p384 { Algorithm::ES384 } else { Algorithm::ES256 },
            pkcs8,
            public: kp.public_key().as_ref().to_vec(),
        }
    }
    /// An RSA key of `bits` bits, made by `openssl` (`ring` makes none): one per test program and length.
    pub(crate) fn rsa(kid: &str, bits: u32) -> TestKey {
        static MADE: Mutex<Vec<(u32, Vec<u8>)>> = Mutex::new(Vec::new());
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if !made.iter().any(|m| m.0 == bits) {
            let script = format!("openssl genrsa {bits} 2>/dev/null | openssl rsa -traditional -outform DER 2>/dev/null");
            let out = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
            assert!(out.stdout.len() > 1000, "openssl 3 is needed: {}", String::from_utf8_lossy(&out.stderr));
            made.push((bits, out.stdout));
        }
        let der = made.iter().find(|m| m.0 == bits).unwrap().1.clone();
        TestKey { kid: kid.into(), alg: Algorithm::RS256, pkcs8: der, public: Vec::new() }
    }
    /// The two numbers of the public key, as `openssl` reads them.
    fn rsa_numbers(&self) -> (Vec<u8>, Vec<u8>) {
        let hex = self.openssl(&["rsa", "-inform", "DER", "-in", "KEY", "-noout", "-modulus"], b"");
        let hex = String::from_utf8(hex).unwrap();
        let hex = hex.trim().strip_prefix("Modulus=").unwrap().to_string();
        let n = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        (n, vec![1, 0, 1])
    }
    /// `openssl` with this key in the place of KEY.
    fn openssl(&self, args: &[&str], input: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let file = std::env::temp_dir().join(format!("koval_test_key_{}", uuid::Uuid::new_v4()));
        crate::write_secret_file(&file, "").unwrap();
        std::fs::write(&file, &self.pkcs8).unwrap();
        let args: Vec<&str> = args.iter().map(|a| if *a == "KEY" { file.to_str().unwrap() } else { a }).collect();
        let mut child = std::process::Command::new("openssl").args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(out.status.success(), "openssl {args:?}");
        out.stdout
    }
    /// Signed with RS256 by `openssl` itself, which also takes keys that are too short.
    pub(crate) fn mint_with_openssl(&self, claims: &Value) -> String {
        let signed = format!("{}.{}", B64.encode(json!({"alg": "RS256", "kid": self.kid}).to_string()), B64.encode(claims.to_string()));
        let signature = self.openssl(&["dgst", "-sha256", "-sign", "KEY", "-keyform", "DER"], signed.as_bytes());
        format!("{signed}.{}", B64.encode(signature))
    }
    pub(crate) fn jwk(&self) -> Value {
        if self.alg == Algorithm::RS256 {
            let (n, e) = self.rsa_numbers();
            return json!({"kty": "RSA", "use": "sig", "kid": self.kid, "alg": "RS256", "n": B64.encode(n), "e": B64.encode(e)});
        }
        let n = (self.public.len() - 1) / 2;
        json!({
            "kty": "EC", "use": "sig", "kid": self.kid,
            "crv": if n == 48 { "P-384" } else { "P-256" },
            "alg": if n == 48 { "ES384" } else { "ES256" },
            "x": B64.encode(&self.public[1..1 + n]), "y": B64.encode(&self.public[1 + n..]),
        })
    }
    pub(crate) fn mint(&self, claims: &Value) -> String {
        let mut h = Header::new(self.alg);
        h.kid = Some(self.kid.clone());
        let key = if self.alg == Algorithm::RS256 { EncodingKey::from_rsa_der(&self.pkcs8) } else { EncodingKey::from_ec_der(&self.pkcs8) };
        jsonwebtoken::encode(&h, claims, &key).unwrap()
    }
}

#[derive(Clone)]
struct IdpState {
    base: Arc<Mutex<String>>,
    keys: Arc<Mutex<Vec<Value>>>,
    jwks_hits: Arc<AtomicUsize>,
    disc_hits: Arc<AtomicUsize>,
    discovery_issuer: Arc<Mutex<Option<String>>>,
    /// The key set answers 503 while this is set.
    broken: Arc<std::sync::atomic::AtomicBool>,
    /// How long the key set takes, in milliseconds.
    slow: Arc<AtomicUsize>,
}

pub(crate) struct Idp {
    st: IdpState,
    pub(crate) issuer: String,
}

async fn discovery(State(s): State<IdpState>) -> Json<Value> {
    s.disc_hits.fetch_add(1, Ordering::SeqCst);
    let base = s.base.lock().unwrap().clone();
    let iss = s.discovery_issuer.lock().unwrap().clone().unwrap_or_else(|| base.clone());
    Json(json!({ "issuer": iss, "jwks_uri": format!("{base}/jwks") }))
}

async fn jwks(State(s): State<IdpState>) -> Result<Json<Value>, axum::http::StatusCode> {
    s.jwks_hits.fetch_add(1, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(s.slow.load(Ordering::SeqCst) as u64)).await;
    if s.broken.load(Ordering::SeqCst) {
        return Err(axum::http::StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(Json(json!({ "keys": *s.keys.lock().unwrap() })))
}

impl Idp {
    pub(crate) async fn start(keys: &[&TestKey]) -> Idp {
        let st = IdpState {
            base: Arc::new(Mutex::new(String::new())),
            keys: Arc::new(Mutex::new(keys.iter().map(|k| k.jwk()).collect())),
            jwks_hits: Arc::new(AtomicUsize::new(0)),
            disc_hits: Arc::new(AtomicUsize::new(0)),
            discovery_issuer: Arc::new(Mutex::new(None)),
            broken: Default::default(),
            slow: Default::default(),
        };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .with_state(st.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", l.local_addr().unwrap());
        *st.base.lock().unwrap() = issuer.clone();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Idp { st, issuer }
    }
    pub(crate) fn set_keys(&self, keys: &[&TestKey]) {
        *self.st.keys.lock().unwrap() = keys.iter().map(|k| k.jwk()).collect();
    }
    /// How long the key set takes.
    pub(crate) fn slow(&self, ms: usize) {
        self.st.slow.store(ms, Ordering::SeqCst);
    }
    /// The issuer that the discovery document names.
    pub(crate) fn calls_itself(&self, issuer: &str) {
        *self.st.discovery_issuer.lock().unwrap() = Some(issuer.into());
    }
    pub(crate) fn jwks_hits(&self) -> usize {
        self.st.jwks_hits.load(Ordering::SeqCst)
    }
    pub(crate) fn cfg(&self) -> OidcConfig {
        let issuer = self.issuer.clone();
        config_from_lookup(&|k| match k {
            "KOVAL_OIDC_ISSUER" => Some(issuer.clone()),
            "KOVAL_OIDC_SERVICE_CLIENTS" => Some("ci-bot".into()),
            _ => None,
        })
        .unwrap()
    }
    pub(crate) fn claims(&self, roles: &[&str]) -> Value {
        let now = crate::clock::unix_now();
        json!({
            "iss": self.issuer, "aud": ["koval-api", "account"], "sub": "user-1",
            "azp": "koval-cli", "typ": "Bearer", "iat": now, "exp": now + 300,
            "preferred_username": "alice",
            "resource_access": { "koval-api": { "roles": roles } },
        })
    }
}

/// Test clock the tests can advance.
pub(crate) fn test_clock() -> (Arc<Mutex<Instant>>, Arc<dyn Fn() -> Instant + Send + Sync>) {
    let t = Arc::new(Mutex::new(Instant::now()));
    let t2 = t.clone();
    (t, Arc::new(move || *t2.lock().unwrap()))
}

pub(crate) async fn check(v: &OidcVerifier, token: &str) -> Result<Verified, OidcError> {
    v.prepare(token).await;
    v.read(token)
}

/// The token is good and nobody gave its owner a role.
fn no_role(r: Result<Verified, OidcError>) -> bool {
    r.is_ok_and(|v| !v.decision.has_any() && v.decision.koval_roles().is_empty())
}

pub(crate) fn with(c: &Value, k: &str, val: Value) -> Value {
    let mut c = c.clone();
    c[k] = val;
    c
}

#[tokio::test]
async fn good_token_and_role_mapping() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let id = check(&v, &k.mint(&idp.claims(&["koval-build"]))).await.unwrap();
    assert_eq!(id.decision.subject(), "user-1");
    assert_eq!(id.shown_name, "alice");
    let holds = |v: &Verified| Bundle::ALL.map(|b| v.decision.holds_bundle(b));
    assert_eq!(holds(&id), [true, true, false]);
    let id = check(&v, &k.mint(&idp.claims(&["koval-admin"]))).await.unwrap();
    assert_eq!(holds(&id), [true, true, true]);
    let id = check(&v, &k.mint(&idp.claims(&["koval-read", "offline_access"]))).await.unwrap();
    assert_eq!(holds(&id), [true, false, false]);
    // a service-account client from configuration is accepted
    let c = with(&idp.claims(&["koval-build"]), "azp", json!("ci-bot"));
    assert!(check(&v, &k.mint(&c)).await.is_ok());
}

#[tokio::test]
async fn wrong_issuer_audience_and_string_audience() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let base = idp.claims(&["koval-read"]);
    let r = check(&v, &k.mint(&with(&base, "iss", json!("http://evil.example/realms/koval")))).await;
    assert_eq!(r, Err(OidcError::Invalid("wrong issuer")));
    // a trailing slash is not an exact match
    let r = check(&v, &k.mint(&with(&base, "iss", json!(format!("{}/", idp.issuer))))).await;
    assert_eq!(r, Err(OidcError::Invalid("wrong issuer")));
    let r = check(&v, &k.mint(&with(&base, "aud", json!(["account"])))).await;
    assert_eq!(r, Err(OidcError::Invalid("wrong audience")));
    let r = check(&v, &k.mint(&with(&base, "aud", json!("other")))).await;
    assert_eq!(r, Err(OidcError::Invalid("wrong audience")));
    assert!(check(&v, &k.mint(&with(&base, "aud", json!("koval-api")))).await.is_ok());
    // missing aud entirely
    let mut no_aud = base.clone();
    no_aud.as_object_mut().unwrap().remove("aud");
    assert!(check(&v, &k.mint(&no_aud)).await.is_err());
}

#[tokio::test]
async fn expiry_nbf_and_skew() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let now = crate::clock::unix_now();
    let base = idp.claims(&["koval-read"]);
    let r = check(&v, &k.mint(&with(&base, "exp", json!(now - 3600)))).await;
    assert_eq!(r, Err(OidcError::Invalid("expired")));
    // inside the 60 s skew: accepted; beyond it: rejected
    assert!(check(&v, &k.mint(&with(&base, "exp", json!(now - 30)))).await.is_ok());
    assert_eq!(check(&v, &k.mint(&with(&base, "exp", json!(now - 120)))).await, Err(OidcError::Invalid("expired")));
    let r = check(&v, &k.mint(&with(&base, "nbf", json!(now + 3600)))).await;
    assert_eq!(r, Err(OidcError::Invalid("not yet valid")));
    assert!(check(&v, &k.mint(&with(&base, "nbf", json!(now + 30)))).await.is_ok());
    // exp is mandatory
    let mut no_exp = base.clone();
    no_exp.as_object_mut().unwrap().remove("exp");
    assert!(check(&v, &k.mint(&no_exp)).await.is_err());
}

#[tokio::test]
async fn alg_none_hs256_and_es256_are_rejected() {
    let k = TestKey::new("k1", true);
    let p256 = TestKey::new("k256", false);
    let idp = Idp::start(&[&k, &p256]).await;
    let v = OidcVerifier::new(idp.cfg());
    let claims = idp.claims(&["koval-admin"]);
    // alg none, unsigned
    let h = B64.encode(br#"{"alg":"none","typ":"JWT","kid":"k1"}"#);
    let p = B64.encode(claims.to_string());
    assert!(check(&v, &format!("{h}.{p}.")).await.is_err());
    // HS256 using the public key as the HMAC secret
    let mut hh = Header::new(Algorithm::HS256);
    hh.kid = Some("k1".into());
    let hs = jsonwebtoken::encode(&hh, &claims, &EncodingKey::from_secret(&k.public)).unwrap();
    assert_eq!(check(&v, &hs).await, Err(OidcError::Invalid("algorithm not allowed")));
    // the P-256 key is in the JWKS, but ES256 is not on the allow-list
    assert_eq!(check(&v, &p256.mint(&claims)).await, Err(OidcError::Invalid("algorithm not allowed")));
    // configuration can never enable none or HS*
    assert!(parse_alg("none").is_err());
    assert!(parse_alg("HS256").is_err());
    assert!(parse_alg("hs512").is_err());
}

#[tokio::test]
async fn p256_and_ed25519_are_rejected_even_with_a_matching_key_in_the_jwks() {
    let k = TestKey::new("k1", true);
    let p256 = TestKey::new("k256", false);
    let idp = Idp::start(&[&k, &p256]).await;
    // Ed25519 JWK next to the P-384 one; it must be ignored.
    idp.st.keys.lock().unwrap().push(json!({"kty":"OKP","crv":"Ed25519","kid":"ed1","use":"sig","alg":"EdDSA","x":B64.encode([7u8; 32])}));
    let v = OidcVerifier::new(idp.cfg());
    let claims = idp.claims(&["koval-admin"]);
    assert_eq!(check(&v, &p256.mint(&claims)).await, Err(OidcError::Invalid("algorithm not allowed")));
    // EdDSA header with the Ed25519 kid (signature is garbage; it must not matter)
    let h = B64.encode(r#"{"alg":"EdDSA","typ":"JWT","kid":"ed1"}"#);
    let eddsa = format!("{h}.{}.{}", B64.encode(claims.to_string()), B64.encode([0u8; 64]));
    assert_eq!(check(&v, &eddsa).await, Err(OidcError::Invalid("algorithm not allowed")));
    // configuration cannot enable them
    for a in ["ES256", "EdDSA", "Ed25519"] {
        let e = parse_alg(a).unwrap_err();
        assert!(e.contains("256-bit curves are not accepted; use ES384"), "{e}");
    }
    let r = config_from_lookup(&|k| match k {
        "KOVAL_AUTH_MODE" => Some("oidc".into()),
        "KOVAL_OIDC_ISSUER" => Some("https://idp.example/realms/koval".into()),
        "KOVAL_OIDC_ALGS" => Some("ES384,ES256".into()),
        _ => None,
    });
    assert!(r.unwrap_err().contains("256-bit"));
    assert!(parse_alg("ML-DSA-65").is_err());
}

#[tokio::test]
async fn unknown_kid_triggers_refetch_and_rotation_works() {
    let old = TestKey::new("old", true);
    let new = TestKey::new("new", true);
    let idp = Idp::start(&[&old]).await;
    let v = OidcVerifier::new(idp.cfg());
    assert!(check(&v, &old.mint(&idp.claims(&["koval-read"]))).await.is_ok());
    assert_eq!(idp.jwks_hits(), 1);
    // rotation: the realm now signs with a new key and drops the old one
    idp.set_keys(&[&new]);
    let t_new = new.mint(&idp.claims(&["koval-read"]));
    // within the rate limit window the refetch is refused: still unknown
    assert_eq!(check(&v, &t_new).await, Err(OidcError::Invalid("unknown key")));
    assert_eq!(idp.jwks_hits(), 1);
}

#[tokio::test]
async fn refetch_after_interval_picks_up_rotated_key_and_drops_old() {
    let old = TestKey::new("old", true);
    let new = TestKey::new("new", true);
    let idp = Idp::start(&[&old]).await;
    let (now, clock) = test_clock();
    let v = OidcVerifier::with_clock(idp.cfg(), clock);
    assert!(check(&v, &old.mint(&idp.claims(&["koval-read"]))).await.is_ok());
    idp.set_keys(&[&new]);
    *now.lock().unwrap() += JWKS_MIN_REFETCH + Duration::from_secs(1);
    assert!(check(&v, &new.mint(&idp.claims(&["koval-read"]))).await.is_ok());
    assert_eq!(idp.jwks_hits(), 2);
    // the old key left the JWKS and is no longer trusted
    assert_eq!(check(&v, &old.mint(&idp.claims(&["koval-read"]))).await, Err(OidcError::Invalid("unknown key")));
}

#[tokio::test]
async fn unknown_kid_flood_is_rate_limited() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let (now, clock) = test_clock();
    let v = OidcVerifier::with_clock(idp.cfg(), clock);
    let stranger = TestKey::new("stranger", true);
    for i in 0..40 {
        let mut h = Header::new(Algorithm::ES384);
        h.kid = Some(format!("bogus-{i}"));
        let t = jsonwebtoken::encode(&h, &idp.claims(&["koval-read"]), &EncodingKey::from_ec_der(&stranger.pkcs8)).unwrap();
        assert!(check(&v, &t).await.is_err());
    }
    assert_eq!(idp.jwks_hits(), 1, "40 bogus kids must cause one fetch");
    *now.lock().unwrap() += JWKS_MIN_REFETCH + Duration::from_secs(1);
    let _ = check(&v, &stranger.mint(&idp.claims(&["koval-read"]))).await;
    assert_eq!(idp.jwks_hits(), 2);
}

#[tokio::test]
async fn disallowed_algorithm_or_missing_kid_never_fetches() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    for i in 0..5 {
        let mut hh = Header::new(Algorithm::HS256);
        hh.kid = Some(format!("x{i}"));
        let t = jsonwebtoken::encode(&hh, &idp.claims(&["koval-read"]), &EncodingKey::from_secret(b"s")).unwrap();
        let _ = check(&v, &t).await;
    }
    assert_eq!(idp.jwks_hits(), 0);
}

#[tokio::test]
async fn discovery_issuer_mismatch_yields_no_keys() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    *idp.st.discovery_issuer.lock().unwrap() = Some("http://evil.example".into());
    let v = OidcVerifier::new(idp.cfg());
    assert_eq!(check(&v, &k.mint(&idp.claims(&["koval-read"]))).await, Err(OidcError::Invalid("unknown key")));
    assert_eq!(idp.jwks_hits(), 0);
}

#[tokio::test]
async fn missing_role_typ_and_azp() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let base = idp.claims(&[]);
    assert!(no_role(check(&v, &k.mint(&base)).await));
    // roles on a different client are not KOVAL roles
    let other = with(&base, "resource_access", json!({ "account": { "roles": ["koval-admin"] } }));
    assert!(no_role(check(&v, &k.mint(&other)).await));
    // no resource_access at all
    let mut bare = base.clone();
    bare.as_object_mut().unwrap().remove("resource_access");
    assert!(no_role(check(&v, &k.mint(&bare)).await));
    let ok = idp.claims(&["koval-read"]);
    assert_eq!(check(&v, &k.mint(&with(&ok, "typ", json!("ID")))).await, Err(OidcError::Invalid("not an access token")));
    assert_eq!(check(&v, &k.mint(&with(&ok, "azp", json!("some-other-client")))).await, Err(OidcError::Invalid("client not allowed")));
    let mut no_azp = ok.clone();
    no_azp.as_object_mut().unwrap().remove("azp");
    assert_eq!(check(&v, &k.mint(&no_azp)).await, Err(OidcError::Invalid("missing azp")));
    // typ absent is accepted
    let mut no_typ = ok.clone();
    no_typ.as_object_mut().unwrap().remove("typ");
    assert!(check(&v, &k.mint(&no_typ)).await.is_ok());
}

/// A time claim that is present must be a whole number.
#[tokio::test]
async fn a_token_whose_time_claims_are_not_numbers_is_refused() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let now = crate::clock::unix_now();
    let good = with(&with(&idp.claims(&["koval-read"]), "nbf", json!(now - 10)), "iat", json!(now - 10));
    assert!(check(&v, &k.mint(&good)).await.is_ok());
    let mut bare = good.clone();
    bare.as_object_mut().unwrap().retain(|name, _| name != "nbf" && name != "iat");
    assert!(check(&v, &k.mint(&bare)).await.is_ok(), "nbf and iat may be absent");
    let mut accepted = Vec::new();
    for claim in ["exp", "nbf", "iat"] {
        for bad in [json!("9999999999"), json!(1e300), json!(null), json!([9999999999u64])] {
            if check(&v, &k.mint(&with(&good, claim, bad.clone()))).await.is_ok() {
                accepted.push(format!("{claim}: {bad}"));
            }
        }
    }
    assert!(accepted.is_empty(), "accepted: {accepted:?}");
}

#[test]
fn config_parsing() {
    let get = |m: &'static [(&'static str, &'static str)]| {
        move |k: &str| m.iter().find(|(a, _)| *a == k).map(|(_, b)| b.to_string())
    };
    // nothing configured, an old mode, or an unknown one: one sentence that
    // says what to set, in English and Polish
    for bad in [&[][..], &[("KOVAL_AUTH_MODE", "oidc")], &[("KOVAL_AUTH_MODE", "legacy")], &[("KOVAL_AUTH_MODE", "both"), ("KOVAL_OIDC_ISSUER", "https://x")], &[("KOVAL_AUTH_MODE", "bogus"), ("KOVAL_OIDC_ISSUER", "https://x")]] {
        let e = config_from_lookup(&|k| bad.iter().find(|(a, _)| *a == k).map(|(_, b): &(&str, &str)| b.to_string())).unwrap_err();
        assert!(e.contains("set KOVAL_OIDC_ISSUER") && e.contains("ustaw KOVAL_OIDC_ISSUER"), "{bad:?}: {e}");
    }
    // plain http only for loopback
    assert!(config_from_lookup(&get(&[("KOVAL_OIDC_ISSUER", "http://idp.example/realms/koval")])).is_err());
    // an empty mode means oidc
    let c = config_from_lookup(&get(&[("KOVAL_AUTH_MODE", ""), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:8180/realms/koval/")])).unwrap();
    assert_eq!(c.issuer, "http://127.0.0.1:8180/realms/koval");
    assert_eq!(c.audience, "koval-api");
    assert_eq!(c.algs, vec![crate::rolemap::Algorithm::Es384]);
    assert_eq!(c.allowed_clients, vec!["koval-cli".to_string(), "koval-panel".to_string()]);
    // a provider whose CLI client has another name
    let c = config_from_lookup(&get(&[("KOVAL_OIDC_ISSUER", "https://x"), ("KOVAL_OIDC_CLI_CLIENT", "my-cli")])).unwrap();
    assert_eq!((c.cli_client_id.as_str(), c.allowed_clients.clone()), ("my-cli", vec!["my-cli".to_string(), "koval-panel".to_string()]));
    // HS* in the allow-list is a startup error
    assert!(config_from_lookup(&get(&[("KOVAL_OIDC_ISSUER", "https://x"), ("KOVAL_OIDC_ALGS", "ES384,HS256")])).is_err());
    // RS256 is switched on in the role file, for one provider
    let e = config_from_lookup(&get(&[("KOVAL_OIDC_ISSUER", "https://x"), ("KOVAL_OIDC_ALGS", "RS256")])).unwrap_err();
    assert!(e.contains("KOVAL_ROLE_MAP"), "{e}");
}

// ---- request-level behaviour: identity, ownership, modes, HTTP codes ----

fn settings(idp: &Idp) -> AuthSettings {
    AuthSettings { oidc: Arc::new(OidcVerifier::new(idp.cfg())), signin: Default::default() }
}

async fn authn(s: &AuthSettings, conn: &rusqlite::Connection, tok: &str, need: Need) -> Result<schema::Token, AuthError> {
    s.oidc.prepare(tok).await;
    auth::authenticate_request(s, conn, tok, crate::clock::now(), 1000, need)
}

#[tokio::test]
async fn ownership_follows_sub_and_admin_role() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let s = settings(&idp);
    let conn = db::init_db(":memory:").unwrap();
    let tok = |sub: &str, roles: &[&str]| k.mint(&with(&idp.claims(roles), "sub", json!(sub)));

    let alice = authn(&s, &conn, &tok("sub-alice", &["koval-build"]), Need::Build).await.unwrap();
    let bob = authn(&s, &conn, &tok("sub-bob", &["koval-build"]), Need::Build).await.unwrap();
    assert_ne!(alice.id, bob.id);
    // same sub, new token -> same principal
    let alice2 = authn(&s, &conn, &tok("sub-alice", &["koval-build"]), Need::Build).await.unwrap();
    assert_eq!(alice.id, alice2.id);

    db::insert_job(&conn, "job-a", alice.id, "https://example.com/r", "main", &schema::HardwareProfile { ..Default::default() }, "2026-01-01T00:00:00Z", "standard", None).unwrap();
    assert!(db::job_accessible_to(&conn, "job-a", alice.id, false).unwrap());
    assert!(!db::job_accessible_to(&conn, "job-a", bob.id, false).unwrap());

    // the cache follows the principal: both of alice's tokens reach her entry
    let archive = std::env::temp_dir().join(format!("koval_oidc_cache_{}", uuid::Uuid::new_v4()));
    std::fs::write(&archive, "a").unwrap();
    db::update_job_status(&conn, "job-a", "done", None, None, None).unwrap();
    db::insert_artifact(&conn, "job-a", &archive.to_string_lossy(), 1, "ab").unwrap();
    db::insert_cache_entry(&conn, "key", "job-a", "2026-01-01T00:00:00Z").unwrap();
    assert!(crate::worker::lookup_cached_artifact(&conn, alice2.id, "key").is_some());
    assert!(crate::worker::lookup_cached_artifact(&conn, bob.id, "key").is_none());
    std::fs::remove_file(&archive).unwrap();

    // a koval-admin sees everything, and only the request whose token says so
    let reaches = |roles: &[&str]| {
        let who = auth::authenticate(&s, &conn, &tok("sub-boss", roles), crate::clock::now(), 1000, false).unwrap();
        (who.token.id, who.rights.allows("job.read", crate::rolemap::Scope::All))
    };
    let (boss, demoted) = (reaches(&["koval-admin"]), reaches(&["koval-build"]));
    assert_eq!(boss.0, demoted.0);
    assert!(boss.1 && !demoted.1);

    assert_eq!(db::principal_subject(&conn, alice.id).unwrap(), "sub-alice");
    // a principal row can never be authenticated by its stored hash
    let row_hash = db::get_active_tokens_by_prefix(&conn, db::OIDC_ROW_PREFIX).unwrap();
    assert_eq!(row_hash.len(), 3);
    assert_eq!(auth::authenticate_request(&s, &conn, &row_hash[0].token_hash, crate::clock::now(), 100, Need::Read), Err(AuthError::InvalidToken));
    // revoking the principal blocks the user
    db::revoke_token(&conn, bob.id).unwrap();
    assert_eq!(authn(&s, &conn, &tok("sub-bob", &["koval-build"]), Need::Build).await, Err(AuthError::InactiveToken));
}

#[tokio::test]
async fn read_only_role_cannot_build_and_no_role_is_forbidden() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let s = settings(&idp);
    let conn = db::init_db(":memory:").unwrap();
    let ro = k.mint(&idp.claims(&["koval-read"]));
    assert!(authn(&s, &conn, &ro, Need::Read).await.is_ok());
    assert!(matches!(authn(&s, &conn, &ro, Need::Build).await, Err(AuthError::Forbidden(_))));
    let none = k.mint(&idp.claims(&[]));
    let e = authn(&s, &conn, &none, Need::Read).await.unwrap_err();
    assert!(matches!(e, AuthError::Forbidden(_)));
    assert_eq!(auth::error_response(&e).status(), axum::http::StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(auth::error_response(&e).into_body(), usize::MAX).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("KV-A0003"));
    // a forbidden request must not create a principal row
    assert!(db::get_active_tokens_by_prefix(&conn, db::OIDC_ROW_PREFIX).unwrap().len() == 1);
    assert_eq!(auth::error_response(&AuthError::Oidc("expired")).status(), axum::http::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_api_token_is_refused_and_break_glass_stands_beside_accounts() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let conn = db::init_db(":memory:").unwrap();
    let s = settings(&idp);
    let old = auth::generate_token();
    db::insert_token_ex(&conn, &auth::hash_token_fast(&old), "old", &crate::clock::now_stored(), Some(&auth::lookup_prefix(&old)), true).unwrap();
    assert_eq!(authn(&s, &conn, &old, Need::Read).await, Err(AuthError::InvalidToken));
    let glass = auth::generate_token();
    db::insert_break_glass(&conn, &auth::hash_token_fast(&glass), &auth::lookup_prefix(&glass), &crate::clock::now_stored(), "9999-01-01T00:00:00+00:00").unwrap();
    let t = authn(&s, &conn, &glass, Need::Build).await.unwrap();
    assert_eq!(db::principal_subject(&conn, t.id).unwrap(), format!("legacy:{}", t.id));
    assert!(authn(&s, &conn, &k.mint(&idp.claims(&["koval-build"])), Need::Build).await.is_ok());
}

/// An agent or CI: client credentials, its client named in
/// `KOVAL_OIDC_SERVICE_CLIENTS` (here `ci-bot`).
#[tokio::test]
async fn a_service_account_builds_and_an_unlisted_client_does_not() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let conn = db::init_db(":memory:").unwrap();
    let s = settings(&idp);
    let service = |azp: &str| {
        let c = with(&idp.claims(&["koval-build"]), "azp", json!(azp));
        k.mint(&with(&c, "preferred_username", json!(format!("service-account-{azp}"))))
    };
    let t = authn(&s, &conn, &service("ci-bot"), Need::Build).await.unwrap();
    assert_eq!(t.name, "oidc:service-account-ci-bot");
    assert!(matches!(authn(&s, &conn, &service("other-bot"), Need::Build).await, Err(AuthError::Oidc("client not allowed"))));
}

#[tokio::test]
async fn a_failed_jwt_never_falls_back_to_break_glass() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let conn = db::init_db(":memory:").unwrap();
    // A stored secret whose plaintext happens to look like a JWT.
    let lookalike = "eyJhbGciOiJFUzM4NCJ9.eyJzdWIiOiJ4In0.c2ln";
    auth::store_token(&conn, lookalike, "lookalike", &crate::clock::now_stored(), true).unwrap();
    assert!(matches!(authn(&settings(&idp), &conn, lookalike, Need::Read).await, Err(AuthError::Oidc(_))));
}

#[tokio::test]
async fn http_routes_return_401_403_and_whoami_sub() {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::util::ServiceExt;
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let conn = db::init_db(":memory:").unwrap();
    let (queue, _rx) = crate::queue::JobQueue::new(5);
    let state = crate::routes::AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: std::path::PathBuf::from("/nonexistent"),
        rate_limit_limit: 100,
        auth: settings(&idp),
        streams: Default::default(),
        plans: Default::default(),
    };
    let app = crate::router(state);
    let get_as = |uri: &str, tok: String| {
        let r = Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {tok}")).body(Body::empty()).unwrap();
        let app = app.clone();
        async move { app.oneshot(r).await.unwrap() }
    };
    let read = k.mint(&idp.claims(&["koval-read"]));
    let r = get_as("/whoami", read.clone()).await;
    assert_eq!(r.status(), StatusCode::OK);
    let body = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["sub"], "user-1");
    assert_eq!(v["is_admin"], false);
    assert_eq!(get_as("/jobs", read.clone()).await.status(), StatusCode::OK);
    // admin-only route with a non-admin role: 403 (flag from role, not DB leftovers)
    assert_eq!(get_as("/admin/tokens", read.clone()).await.status(), StatusCode::FORBIDDEN);
    let admin = k.mint(&idp.claims(&["koval-admin"]));
    assert_eq!(get_as("/admin/tokens", admin.clone()).await.status(), StatusCode::OK);
    // principals are what the list holds
    let list = |uri: &'static str| {
        let admin = admin.clone();
        let get_as = &get_as;
        async move {
            let r = get_as(uri, admin).await;
            let b = axum::body::to_bytes(r.into_body(), 65536).await.unwrap();
            serde_json::from_slice::<Value>(&b).unwrap()
        }
    };
    let all = list("/admin/tokens").await;
    assert!(all.as_array().unwrap().iter().any(|t| t["name"].as_str().unwrap().starts_with("oidc:")));
    // no role -> 403; garbage JWT -> 401
    assert_eq!(get_as("/whoami", k.mint(&idp.claims(&[]))).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(get_as("/whoami", "eyJx.eyJy.z".into()).await.status(), StatusCode::UNAUTHORIZED);
    // read-only role on a build route -> 403
    let r = Request::builder().method("POST").uri("/build").header(header::AUTHORIZATION, format!("Bearer {read}"))
        .header(header::CONTENT_TYPE, "application/json").body(Body::from("{}")).unwrap();
    let st = app.clone().oneshot(r).await.unwrap().status();
    // Authorization is decided before the body is parsed: an invalid body
    // from a caller without the role must not reveal the request schema.
    assert_eq!(st, StatusCode::FORBIDDEN);
    // a plan needs the same role as a build
    for (bearer, want) in [(Some(&read), StatusCode::FORBIDDEN), (None, StatusCode::UNAUTHORIZED)] {
        let mut r = Request::builder().method("POST").uri("/plan").header(header::CONTENT_TYPE, "application/json");
        if let Some(t) = bearer {
            r = r.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        assert_eq!(app.clone().oneshot(r.body(Body::from("{}")).unwrap()).await.unwrap().status(), want);
    }
    let r = Request::builder().method("POST").uri("/build")
        .header(header::CONTENT_TYPE, "application/json").body(Body::from("{}")).unwrap();
    let resp = app.clone().oneshot(r).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let b = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    assert!(!String::from_utf8_lossy(&b).contains("hardware"), "schema leaked to anonymous caller");
    // a builder with a bad body gets a 422 only after authentication
    let builder = k.mint(&idp.claims(&["koval-build"]));
    let r = Request::builder().method("POST").uri("/build").header(header::AUTHORIZATION, format!("Bearer {builder}"))
        .header(header::CONTENT_TYPE, "application/json").body(Body::from("{}")).unwrap();
    assert_eq!(app.clone().oneshot(r).await.unwrap().status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ---- /auth/config, include_oidc listing, restore ----

pub(crate) fn auth_app(s: AuthSettings) -> (Router, Arc<Mutex<rusqlite::Connection>>) {
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let (queue, _rx) = crate::queue::JobQueue::new(5);
    let state = crate::routes::AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: std::path::PathBuf::from("/nonexistent"),
        rate_limit_limit: 1000,
        auth: s,
        streams: Default::default(),
        plans: Default::default(),
    };
    let app = crate::router(state);
    (app, conn)
}

async fn call(app: &Router, method: &str, uri: &str, tok: Option<&str>) -> (axum::http::StatusCode, String) {
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::util::ServiceExt;
    let mut r = Request::builder().method(method).uri(uri);
    if let Some(t) = tok {
        r = r.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let resp = app.clone().oneshot(r.body(Body::empty()).unwrap()).await.unwrap();
    let st = resp.status();
    let b = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
    (st, String::from_utf8_lossy(&b).to_string())
}

#[tokio::test]
async fn auth_config_names_the_provider_without_authentication() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let (app, _) = auth_app(settings(&idp));
    let (st, body) = call(&app, "GET", "/auth/config", None).await;
    assert_eq!(st, axum::http::StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v, json!({"schema":1,"mode":"oidc","issuer":idp.issuer,"audience":"koval-api","cli_client_id":"koval-cli"}));
}

#[test]
fn server_rejects_unacceptable_issuers_at_startup() {
    let get = |iss: &'static str| move |k: &str| match k {
        "KOVAL_AUTH_MODE" => Some("oidc".to_string()),
        "KOVAL_OIDC_ISSUER" => Some(iss.to_string()),
        _ => None,
    };
    assert!(config_from_lookup(&get("https://idp.example/realms/k")).is_ok());
    assert!(config_from_lookup(&get("http://localhost:8180/realms/k")).is_ok());
    assert!(config_from_lookup(&get("http://idp.example/realms/k")).is_err());
    assert!(config_from_lookup(&get("http://127.0.0.1.evil.example/r")).is_err());
}

#[tokio::test]
async fn listing_block_restore_and_access_after_restore() {
    use axum::http::StatusCode;
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let (app, conn) = auth_app(settings(&idp));
    let now = crate::clock::now_stored();
    let (glass_admin_id, glass_admin) = auth::create_token(&conn.lock().unwrap(), "root", &now, true).unwrap();
    let (plain_id, plain_user) = auth::create_token(&conn.lock().unwrap(), "plain", &now, false).unwrap();
    let user = k.mint(&with(&idp.claims(&["koval-build"]), "sub", json!("sub-u")));
    let admin = k.mint(&with(&idp.claims(&["koval-admin"]), "sub", json!("sub-a")));
    assert_eq!(call(&app, "GET", "/whoami", Some(&user)).await.0, StatusCode::OK);
    assert_eq!(call(&app, "GET", "/whoami", Some(&admin)).await.0, StatusCode::OK);
    let pid = db::principal_id_for_test(&conn.lock().unwrap(), "sub-u");

    // the list holds principals, and rows that have an end (break-glass)
    let (_, b) = call(&app, "GET", "/admin/tokens", Some(&glass_admin)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    let row = v.as_array().unwrap().iter().find(|t| t["id"] == pid).unwrap();
    assert_eq!((row["oidc"].clone(), row["active"].clone()), (json!(true), json!(true)));

    // block the principal
    assert_eq!(call(&app, "DELETE", &format!("/admin/tokens/{pid}"), Some(&glass_admin)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/whoami", Some(&user)).await.0, StatusCode::UNAUTHORIZED);
    // blocked rows stay visible (as blocked) so the id can be found
    let (_, b) = call(&app, "GET", "/admin/tokens?include_oidc=true", Some(&glass_admin)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    let row = v.as_array().unwrap().iter().find(|t| t["id"] == pid).unwrap();
    assert_eq!(row["active"], false);

    // restore is admin-only
    let uri = format!("/admin/tokens/{pid}/restore");
    assert_eq!(call(&app, "POST", &uri, Some(&plain_user)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&app, "POST", &uri, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&app, "GET", "/whoami", Some(&user)).await.0, StatusCode::UNAUTHORIZED);
    // an admin restores; the principal regains access; audit recorded
    assert_eq!(call(&app, "POST", &uri, Some(&admin)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/whoami", Some(&user)).await.0, StatusCode::OK);
    let (by, at): (String, String) = conn.lock().unwrap()
        .query_row("SELECT restored_by, restored_at FROM tokens WHERE id = ?1", [pid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(by, "sub-a");
    assert!(!at.is_empty());

    // what is no principal is never restored
    assert_eq!(call(&app, "DELETE", &format!("/admin/tokens/{plain_id}"), Some(&glass_admin)).await.0, StatusCode::NO_CONTENT);
    let (st, body) = call(&app, "POST", &format!("/admin/tokens/{plain_id}/restore"), Some(&glass_admin)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(body.contains("KV-U0004"));
    assert_eq!(call(&app, "GET", "/whoami", Some(&plain_user)).await.0, StatusCode::UNAUTHORIZED);
    // unknown id
    assert_eq!(call(&app, "POST", "/admin/tokens/99999/restore", Some(&glass_admin)).await.0, StatusCode::NOT_FOUND);
    let _ = glass_admin_id;
}

/// The keys come from the address that the issuer names, and from nowhere else.
#[tokio::test]
async fn keys_are_not_taken_from_where_a_redirect_points() {
    let stranger = TestKey::new("stranger", true);
    let other = Idp::start(&[&stranger]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (issuer, to) = (base.clone(), format!("{}/jwks", other.issuer));
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(move || async move { Json(json!({ "issuer": issuer, "jwks_uri": format!("{issuer}/jwks") })) }))
        .route("/jwks", get(move || async move { axum::response::Redirect::temporary(&to) }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut cfg = other.cfg();
    cfg.issuer = base.clone();
    let v = OidcVerifier::new(cfg);
    let r = check(&v, &stranger.mint(&with(&other.claims(&["koval-admin"]), "iss", json!(base)))).await;
    assert_eq!(r, Err(OidcError::Invalid("unknown key")));
}

/// A key that left the provider is dropped in time, also while only known keys are used.
#[tokio::test]
async fn a_removed_key_is_dropped_although_its_successor_is_known() {
    let (old, new) = (TestKey::new("old", true), TestKey::new("new", true));
    let idp = Idp::start(&[&old, &new]).await;
    let (now, clock) = test_clock();
    let v = OidcVerifier::with_clock(idp.cfg(), clock);
    let token = |k: &TestKey| k.mint(&idp.claims(&["koval-read"]));
    assert!(check(&v, &token(&new)).await.is_ok());
    idp.set_keys(&[&new]);
    *now.lock().unwrap() += Duration::from_secs(3600);
    assert!(check(&v, &token(&new)).await.is_ok());
    assert_eq!(check(&v, &token(&old)).await, Err(OidcError::Invalid("unknown key")), "an hour after the key was removed");
}

/// A provider that answers `/jwks` with whatever the test says.
async fn provider_answering(keys: axum::response::Response<String>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let issuer = base.clone();
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(move || async move { Json(json!({ "issuer": issuer, "jwks_uri": format!("{issuer}/jwks") })) }))
        .route(
            "/jwks",
            get(move || {
                let keys = keys.clone();
                async move { keys }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// Keys count only in a plain, whole answer of a sane size.
#[tokio::test]
async fn keys_in_a_redirect_an_error_or_a_huge_answer_do_not_count() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let set = json!({ "keys": [k.jwk()] }).to_string();
    let answer = |status: u16, body: String| axum::http::Response::builder().status(status).header("location", "/elsewhere").body(body).unwrap();
    for (status, body, good) in [(200, set.clone(), true), (307, set.clone(), false), (203, set.clone(), false), (500, set.clone(), false), (200, format!("{set}{}", " ".repeat(600 * 1024)), false)] {
        let size = body.len();
        let base = provider_answering(answer(status, body)).await;
        let mut cfg = idp.cfg();
        cfg.issuer = base.clone();
        let v = OidcVerifier::new(cfg);
        let r = check(&v, &k.mint(&with(&idp.claims(&["koval-read"]), "iss", json!(base)))).await;
        assert_eq!(r.is_ok(), good, "{status}, {size} bytes: {r:?}");
    }
}

/// The provider stops answering: the last keys stay good for an hour after it
/// gave them, it is asked every 30 seconds at most, and once it is back all is
/// as before.
#[tokio::test]
async fn an_outage_of_the_provider_throws_nobody_out_for_an_hour() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let (now, clock) = test_clock();
    let v = OidcVerifier::with_clock(idp.cfg(), clock);
    let token = k.mint(&idp.claims(&["koval-read"]));
    let pass = |s: u64| *now.lock().unwrap() += Duration::from_secs(s);
    assert!(check(&v, &token).await.is_ok());
    pass(599);
    assert!(check(&v, &token).await.is_ok());
    assert_eq!(idp.jwks_hits(), 1, "fresh keys are not asked for again");
    idp.st.broken.store(true, Ordering::SeqCst);
    pass(61);
    for _ in 0..20 {
        assert!(check(&v, &token).await.is_ok(), "11 minutes");
    }
    assert_eq!(idp.jwks_hits(), 2, "one attempt in 30 seconds");
    pass(31);
    assert!(check(&v, &token).await.is_ok());
    assert_eq!(idp.jwks_hits(), 3);
    pass(3600 - 599 - 61 - 31 - 1);
    assert!(check(&v, &token).await.is_ok(), "just under an hour");
    pass(31);
    let hits = idp.jwks_hits();
    for _ in 0..20 {
        assert_eq!(check(&v, &token).await, Err(OidcError::Invalid("unknown key")), "more than an hour");
    }
    assert_eq!(idp.jwks_hits(), hits + 1);
    idp.st.broken.store(false, Ordering::SeqCst);
    pass(31);
    assert!(check(&v, &token).await.is_ok(), "the provider is back");
}

/// While one request asks a slow provider, others with a known key do not wait,
/// and a client that hangs up does not stop the question.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_provider_holds_up_one_request_and_a_hang_up_loses_no_keys() {
    let (old, new) = (TestKey::new("old", true), TestKey::new("new", true));
    let idp = Idp::start(&[&old]).await;
    let (now, clock) = test_clock();
    let v = Arc::new(OidcVerifier::with_clock(idp.cfg(), clock));
    let token = |k: &TestKey| k.mint(&idp.claims(&["koval-read"]));
    assert!(check(&v, &token(&old)).await.is_ok());
    idp.set_keys(&[&new]);
    idp.st.slow.store(1500, Ordering::SeqCst);
    *now.lock().unwrap() += Duration::from_secs(700);
    // This one asks, and is gone before the answer.
    assert!(tokio::time::timeout(Duration::from_millis(300), v.prepare(&token(&old))).await.is_err());
    let start = Instant::now();
    assert!(check(&v, &token(&old)).await.is_ok());
    assert!(start.elapsed() < Duration::from_millis(700), "waited {:?}", start.elapsed());
    // An unknown key waits for the question that is under way.
    assert!(check(&v, &token(&new)).await.is_ok());
    assert_eq!(check(&v, &token(&old)).await, Err(OidcError::Invalid("unknown key")));
    assert_eq!(idp.jwks_hits(), 2);
}

impl TestKey {
    /// A token with exactly these bytes as header and claims, signed well (P-384 only).
    fn mint_raw(&self, header: &str, claims: &str) -> String {
        let rng = SystemRandom::new();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &self.pkcs8, &rng).unwrap();
        let signed = format!("{}.{}", B64.encode(header), B64.encode(claims));
        let signature = pair.sign(&rng, signed.as_bytes()).unwrap();
        format!("{signed}.{}", B64.encode(signature.as_ref()))
    }
}

/// What the form of a token must be, whoever signed it.
#[tokio::test]
async fn a_token_is_read_strictly() {
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let v = OidcVerifier::new(idp.cfg());
    let claims = idp.claims(&["koval-read"]).to_string();
    let plain = r#"{"alg":"ES384","kid":"k1","typ":"JWT"}"#;
    let good = k.mint_raw(plain, &claims);
    assert!(check(&v, &good).await.is_ok());
    // Marks that Microsoft and others put there change nothing, a key brought along is not looked at.
    let stranger = TestKey::new("k1", true);
    let own = format!(r#""jwk":{}"#, stranger.jwk());
    for more in [r#""x5t":"abc""#, r#""jku":"https://evil.example/keys""#, r#""x5u":"https://evil.example/c""#, own.as_str()] {
        let header = format!(r#"{{"alg":"ES384","kid":"k1",{more}}}"#);
        assert!(check(&v, &k.mint_raw(&header, &claims)).await.is_ok(), "{more}");
        assert!(check(&v, &stranger.mint_raw(&header, &claims)).await.is_err(), "{more}");
    }
    let parts: Vec<&str> = good.split('.').collect();
    let mut bad = vec![
        ("four parts", format!("{good}.")),
        ("two parts", format!("{}.{}", parts[0], parts[1])),
        ("no signature", format!("{}.{}.", parts[0], parts[1])),
        ("padding", format!("{}.{}.{}=", parts[0], parts[1], parts[2])),
        ("a blank", format!("{} .{}.{}", parts[0], parts[1], parts[2])),
        ("a longer signature", format!("{}.{}.{}", parts[0], parts[1], B64.encode([&B64.decode(parts[2]).unwrap()[..], &[0]].concat()))),
        ("a shorter signature", format!("{}.{}.{}", parts[0], parts[1], B64.encode(&B64.decode(parts[2]).unwrap()[..95]))),
        ("a signature of zeros", format!("{}.{}.{}", parts[0], parts[1], B64.encode([0u8; 96]))),
        ("other claims", format!("{}.{}.{}", parts[0], B64.encode(claims.replace("koval-read", "koval-admin")), parts[2])),
    ];
    // RFC 7515, 4.1.11: what must be understood and is not, ends it.
    for header in [
        r#"{"alg":"ES384","kid":"k1","crit":["exp"],"exp":1}"#,
        r#"{"alg":"ES384","kid":"k1","crit":[]}"#,
        r#"{"alg":"ES384","kid":"k1","crit":null}"#,
        r#"{"alg":"ES384","alg":"ES384","kid":"k1"}"#,
        r#"{"alg":"ES384","kid":"k0","kid":"k1"}"#,
        r#"{"alg":["ES384"],"kid":"k1"}"#,
        r#"{"alg":"es384","kid":"k1"}"#,
        r#"{"alg":"ES384","kid":1}"#,
    ] {
        bad.push((header, k.mint_raw(header, &claims)));
    }
    for (name, second) in [("sub", "\"user-2\""), ("aud", "\"koval-api\""), ("exp", "9999999999"), ("resource_access", "{}")] {
        bad.push((name, k.mint_raw(plain, &claims.replacen('{', &format!("{{\"{name}\":{second},"), 1))));
    }
    let twice = claims.replacen(r#""roles":["#, r#""roles":["koval-admin"],"roles":["#, 1);
    assert_ne!(twice, claims);
    bad.push(("a name twice inside", k.mint_raw(plain, &twice)));
    bad.push(("a name twice in a list", k.mint_raw(plain, &claims.replacen('{', r#"{"x":[[{"a":1,"a":1}]],"#, 1))));
    bad.push(("a list", k.mint_raw(plain, &format!("[{claims}]"))));
    let accepted: Vec<_> = futures_util::future::join_all(bad.iter().map(|(name, t)| async { (check(&v, t).await.is_ok(), *name) })).await;
    let accepted: Vec<&str> = accepted.into_iter().filter(|a| a.0).map(|a| a.1).collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}
