//! OIDC resource-server side: validates Keycloak access tokens (JWT) against a
//! cached JWKS. Design: `docs/auth-keycloak.md`.
//!
//! Verification is synchronous and uses only cached keys. Fetching keys is
//! async and happens in `OidcVerifier::prepare`, which a middleware calls
//! before the handlers run (a handler holds a std mutex and cannot await).

use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use crate::rolemap::{Decision, RoleMap, Today};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// Minimum time between two JWKS fetches, whatever the cause.
pub const JWKS_MIN_REFETCH: Duration = Duration::from_secs(30);
/// Keys older than this are asked for again although they are known: a key the
/// provider has removed must not stay good.
pub const JWKS_FRESH: Duration = Duration::from_secs(10 * 60);
/// While the provider does not answer, the last keys stay good this long after
/// it gave them (as long as `rotate-keys.sh` keeps an old key); then nobody
/// signs in with a token until it answers. Break-glass needs no keys.
pub const JWKS_KEEP: Duration = Duration::from_secs(3600);
/// The largest discovery document or key set that is read.
const MAX_DOCUMENT: usize = 512 * 1024;
/// Allowed clock skew for `exp` and `nbf`.
pub const CLOCK_SKEW_S: u64 = 60;

#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub issuer: String,
    pub audience: String,
    /// Client id whose roles are read from `resource_access`.
    pub role_client: String,
    pub algs: Vec<Algorithm>,
    /// The `azp` values of service accounts (`KOVAL_OIDC_SERVICE_CLIENTS`).
    pub service_clients: Vec<String>,
    /// Accepted `azp` values (the OAuth client that obtained the token).
    pub allowed_clients: Vec<String>,
    /// The public client `koval login` uses, announced by `GET /auth/config`.
    pub cli_client_id: String,
}

fn list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Parses one allow-listed algorithm name.
///
/// Policy (docs/provenance.md, trust levels): 256-bit elliptic curves
/// (P-256 / ES256, Ed25519 / EdDSA) are treated as broken and are refused;
/// `none` and `HS*` are never allowed. Only ES384 is supported today.
///
/// Extension point: ML-DSA-44/65/87 (RFC 9964 JOSE names) will be added here
/// and in `key_from_jwk` once Keycloak signs with them. Not implemented.
pub fn parse_alg(name: &str) -> Result<Algorithm, String> {
    let n = name.trim();
    let up = n.to_ascii_uppercase();
    if up == "NONE" || up.starts_with("HS") {
        return Err(format!("algorithm '{n}' is never allowed"));
    }
    match n {
        "ES384" => Ok(Algorithm::ES384),
        "ES256" | "EdDSA" | "Ed25519" => Err(format!("algorithm '{n}': 256-bit curves are not accepted; use ES384")),
        other if other.starts_with("ML-DSA") => Err(format!("algorithm '{other}' is not implemented yet")),
        other => Err(format!("unsupported algorithm '{other}' (supported: ES384)")),
    }
}

/// The sentence a server stops with when it is not told who may come in.
fn needs_issuer(en: &str, pl: &str) -> String {
    format!(
        "koval-server: {en}: KOVAL lets people in only through an identity provider, so set KOVAL_OIDC_ISSUER to its issuer address (docs/auth-keycloak.md).\n\
         koval-server: {pl}: KOVAL wpuszcza tylko przez dostawcę tożsamości, więc ustaw KOVAL_OIDC_ISSUER na adres wystawcy (docs/auth-keycloak.md)."
    )
}

/// Reads the whole auth configuration through `get` (not `std::env` directly,
/// so tests do not race on the process environment). `KOVAL_AUTH_MODE` is
/// empty or `oidc`; the API-token modes of earlier versions are refused.
pub fn config_from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<OidcConfig, String> {
    let mode = get("KOVAL_AUTH_MODE").unwrap_or_default().trim().to_ascii_lowercase();
    if !(mode.is_empty() || mode == "oidc") {
        return Err(needs_issuer(
            &format!("KOVAL_AUTH_MODE={mode} no longer exists, remove it"),
            &format!("KOVAL_AUTH_MODE={mode} już nie istnieje, usuń to ustawienie"),
        ));
    }
    let issuer = get("KOVAL_OIDC_ISSUER")
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| needs_issuer("no identity provider is configured", "nie ustawiono dostawcy tożsamości"))?;
    if !schema::issuer_url_is_acceptable(&issuer) {
        return Err("KOVAL_OIDC_ISSUER must be https (plain http only for loopback)".into());
    }
    let audience = get("KOVAL_OIDC_AUDIENCE").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "koval-api".into());
    let algs_raw = get("KOVAL_OIDC_ALGS").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "ES384".into());
    let algs = list(&algs_raw).iter().map(|a| parse_alg(a)).collect::<Result<Vec<_>, _>>()?;
    if algs.is_empty() {
        return Err("KOVAL_OIDC_ALGS is empty".into());
    }
    let cli_client_id = get("KOVAL_OIDC_CLI_CLIENT").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "koval-cli".into());
    let mut allowed_clients = list(&get("KOVAL_OIDC_CLIENTS").unwrap_or_else(|| format!("{cli_client_id},koval-panel")));
    let service_clients = list(&get("KOVAL_OIDC_SERVICE_CLIENTS").unwrap_or_default());
    allowed_clients.extend(service_clients.clone());
    let role_client = get("KOVAL_OIDC_ROLE_CLIENT").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "koval-api".into());
    Ok(OidcConfig { issuer, audience, role_client, algs, service_clients, allowed_clients, cli_client_id })
}

/// What KOVAL permission a token carries (composites are expanded by Keycloak).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Roles {
    pub read: bool,
    pub build: bool,
    pub admin: bool,
}

impl Roles {
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Roles {
        let mut r = Roles::default();
        for n in names {
            match n {
                "koval-admin" => r.admin = true,
                "koval-build" => r.build = true,
                "koval-read" => r.read = true,
                _ => {}
            }
        }
        // admin implies build implies read
        r.build |= r.admin;
        r.read |= r.build;
        r
    }
    pub fn any(&self) -> bool {
        self.read
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub sub: String,
    pub preferred_username: Option<String>,
    pub azp: String,
    /// The roles the token carries, before any ceiling of its program.
    pub roles: Roles,
    /// Until when the token holds.
    pub exp: Option<u64>,
    /// Who this is and what this request may do (`crate::rolemap`).
    pub decision: Decision,
}

/// A token of the provider that is good in itself, whatever it allows.
#[derive(Debug)]
pub struct Verified {
    pub sub: String,
    /// When the provider says it issued the token.
    pub iat: Option<u64>,
    /// `NoRole` when the token is good and carries no KOVAL role.
    pub identity: Result<Identity, OidcError>,
}

/// The mapping while no role file is configured. Task 4 reads the file here.
fn built_in(cfg: &OidcConfig) -> RoleMap {
    let allowed: Vec<&str> = cfg.allowed_clients.iter().map(String::as_str).collect();
    let services: Vec<&str> = cfg.service_clients.iter().map(String::as_str).collect();
    RoleMap::built_in(&Today {
        issuer: &cfg.issuer,
        audience: &cfg.audience,
        role_client: &cfg.role_client,
        cli_client_id: &cfg.cli_client_id,
        allowed_clients: &allowed,
        service_clients: &services,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OidcError {
    /// Not a usable JWT, signature or claim failure. Coarse static reason.
    Invalid(&'static str),
    /// Valid token, but it carries no KOVAL role (HTTP 403).
    NoRole,
}

#[derive(Deserialize)]
struct ClientRoles {
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    // A time claim that is present must be a whole number.
    #[serde(default, deserialize_with = "whole_number")]
    exp: Option<u64>,
    #[serde(default, rename = "nbf", deserialize_with = "whole_number")]
    _nbf: Option<u64>,
    #[serde(default, deserialize_with = "whole_number")]
    iat: Option<u64>,
    azp: Option<String>,
    typ: Option<String>,
    preferred_username: Option<String>,
    #[serde(default)]
    resource_access: HashMap<String, ClientRoles>,
}

/// A claim that is there must be a whole number; `null` is not.
fn whole_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(d).map(Some)
}

#[derive(Deserialize, Debug)]
struct JwkSet {
    keys: Vec<Jwk>,
}

#[derive(Deserialize, Debug)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

#[derive(Clone)]
struct CachedKey {
    key: DecodingKey,
    alg: Algorithm,
}

/// Builds a verification key from a JWK. Only EC P-384 is accepted; P-256 and
/// Ed25519 (and anything else) are ignored.
fn key_from_jwk(j: &Jwk) -> Option<(String, CachedKey)> {
    let kid = j.kid.clone()?;
    if j.use_.as_deref().is_some_and(|u| u != "sig") {
        return None;
    }
    if j.kty != "EC" || j.crv.as_deref() != Some("P-384") {
        return None;
    }
    if j.alg.as_deref().is_some_and(|a| a != "ES384") {
        return None;
    }
    let key = DecodingKey::from_ec_components(j.x.as_deref()?, j.y.as_deref()?).ok()?;
    Some((kid, CachedKey { key, alg: Algorithm::ES384 }))
}

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Where the provider's keys come from, and the ones it gave.
struct KeySource {
    issuer: String,
    http: reqwest::Client,
    /// The keys and when the provider gave them (never yet: `None`).
    keys: RwLock<(HashMap<String, CachedKey>, Option<Instant>)>,
    jwks_uri: RwLock<Option<String>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Have {
    Fresh,
    /// Still good; the provider should be asked again.
    Old,
    No,
}

pub struct OidcVerifier {
    cfg: OidcConfig,
    map: std::sync::OnceLock<RoleMap>,
    source: Arc<KeySource>,
    /// Serializes fetches (single flight) and remembers the last attempt.
    last_fetch: Arc<tokio::sync::Mutex<Option<Instant>>>,
    clock: Clock,
}

impl KeySource {
    async fn fetch(&self) -> Result<HashMap<String, CachedKey>, String> {
        let known = self.jwks_uri.read().unwrap().clone();
        let uri = match known {
            Some(u) => u,
            None => {
                let doc: serde_json::Value = self.get(&format!("{}/.well-known/openid-configuration", self.issuer)).await?;
                if doc.get("issuer").and_then(|v| v.as_str()) != Some(self.issuer.as_str()) {
                    return Err("discovery issuer does not match KOVAL_OIDC_ISSUER".into());
                }
                let u = doc.get("jwks_uri").and_then(|v| v.as_str()).ok_or("discovery has no jwks_uri")?.to_string();
                if !jwks_uri_is_acceptable(&self.issuer, &u) {
                    return Err("the jwks_uri of the provider must be https (plain http only for loopback)".into());
                }
                *self.jwks_uri.write().unwrap() = Some(u.clone());
                u
            }
        };
        let set: JwkSet = self.get(&uri).await.inspect_err(|_| {
            // The provider may have moved it: the next attempt asks again where the keys are.
            *self.jwks_uri.write().unwrap() = None;
        })?;
        Ok(set.keys.iter().filter_map(key_from_jwk).collect())
    }

    /// A JSON document from exactly this address, of a bounded size.
    async fn get<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let mut r = self.http.get(url).send().await.map_err(|e| e.to_string())?;
        // Also a redirect is no answer.
        if r.status() != reqwest::StatusCode::OK {
            return Err(format!("{url} answered {}", r.status()));
        }
        let mut body = Vec::new();
        while let Some(part) = r.chunk().await.map_err(|e| e.to_string())? {
            if body.len() + part.len() > MAX_DOCUMENT {
                return Err(format!("{url} answered more than {MAX_DOCUMENT} bytes"));
            }
            body.extend_from_slice(&part);
        }
        serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))
    }
}

/// OpenID Connect Discovery 1.0, section 3: `jwks_uri` is https. As with the
/// issuer, http is taken for loopback, and only from an issuer that is http itself.
/// Some providers put a query into it.
fn jwks_uri_is_acceptable(issuer: &str, uri: &str) -> bool {
    let address = uri.split('?').next().unwrap_or("");
    schema::issuer_url_is_acceptable(address)
        && !uri.contains(|c: char| c.is_whitespace() || c.is_control() || c == '#')
        && (address.starts_with("https://") || issuer.starts_with("http://"))
}

impl OidcVerifier {
    pub fn new(cfg: OidcConfig) -> Self {
        Self::with_clock(cfg, Arc::new(Instant::now))
    }

    pub fn with_clock(cfg: OidcConfig, clock: Clock) -> Self {
        // The keys belong to the issuer only when they come from the address it names (RFC 8725, 3.8).
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        let source = Arc::new(KeySource { issuer: cfg.issuer.clone(), http, keys: Default::default(), jwks_uri: Default::default() });
        OidcVerifier { cfg, map: Default::default(), source, last_fetch: Default::default(), clock }
    }

    pub fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    /// Tests only: another mapping than the built-in one, before the first sign-in.
    #[cfg(test)]
    pub(crate) fn set_map(&self, map: RoleMap) {
        assert!(self.map.set(map).is_ok(), "the mapping is in use already");
    }

    /// Makes sure the key for `token`'s `kid` is cached, asking the provider
    /// when it is unknown or was given more than `JWKS_FRESH` ago. At most one
    /// fetch per `JWKS_MIN_REFETCH` for the whole process, whatever the cause
    /// and also after a failure, so a flood of bogus `kid`s cannot hammer
    /// Keycloak. Tokens with a disallowed algorithm or without `kid` never
    /// trigger a fetch.
    pub async fn prepare(&self, token: &str) {
        let Ok(h) = decode_header(token) else { return };
        if !self.cfg.algs.contains(&h.alg) {
            return;
        }
        let Some(kid) = h.kid else { return };
        let mut last = match self.have(&kid) {
            Have::Fresh => return,
            // One request asks; the others go on with the key they have, so a
            // provider that hangs does not hold up everybody.
            Have::Old => match self.last_fetch.clone().try_lock_owned() {
                Ok(l) => l,
                Err(_) => return,
            },
            Have::No => self.last_fetch.clone().lock_owned().await,
        };
        // Another request may have fetched while this one waited for the lock.
        if self.have(&kid) == Have::Fresh {
            return;
        }
        let now = (self.clock)();
        if last.is_some_and(|t| now.saturating_duration_since(t) < JWKS_MIN_REFETCH) {
            return;
        }
        *last = Some(now);
        // A task of its own: a client that hangs up does not stop the fetch it
        // caused, or somebody could keep new keys away from the server.
        let source = self.source.clone();
        let fetch = tokio::spawn(async move {
            match source.fetch().await {
                Ok(map) => *source.keys.write().unwrap() = (map, Some(now)),
                Err(e) => eprintln!("oidc: JWKS fetch failed: {e}"),
            }
            drop(last);
        });
        if let Err(e) = fetch.await {
            eprintln!("oidc: JWKS fetch failed: {e}");
        }
    }

    /// The key of this `kid`, unless the provider gave it too long ago.
    fn key(&self, kid: &str) -> Option<(CachedKey, Duration)> {
        let keys = self.source.keys.read().unwrap();
        let age = (self.clock)().saturating_duration_since(keys.1?);
        keys.0.get(kid).filter(|_| age < JWKS_KEEP).map(|k| (k.clone(), age))
    }

    fn have(&self, kid: &str) -> Have {
        match self.key(kid) {
            Some((_, age)) if age < JWKS_FRESH => Have::Fresh,
            Some(_) => Have::Old,
            None => Have::No,
        }
    }

    /// Tests only: who a token lets in.
    #[cfg(test)]
    pub fn verify(&self, token: &str) -> Result<Identity, OidcError> {
        self.read(token)?.identity
    }

    /// Validates `token` against the cached keys. Pure and synchronous.
    pub fn read(&self, token: &str) -> Result<Verified, OidcError> {
        let header = decode_header(token).map_err(|_| OidcError::Invalid("malformed token"))?;
        // Allow-list first: this is the check that keeps `none`/HS* out even if
        // the library or a future key type would accept them.
        if !self.cfg.algs.contains(&header.alg) {
            return Err(OidcError::Invalid("algorithm not allowed"));
        }
        let kid = header.kid.ok_or(OidcError::Invalid("missing kid"))?;
        let (ck, _) = self.key(&kid).ok_or(OidcError::Invalid("unknown key"))?;
        // Key family must match the header algorithm (no key confusion).
        if ck.alg != header.alg {
            return Err(OidcError::Invalid("algorithm does not match key"));
        }
        let mut v = Validation::new(header.alg);
        v.algorithms = vec![header.alg];
        v.leeway = CLOCK_SKEW_S;
        v.validate_exp = true;
        v.validate_nbf = true;
        v.set_issuer(&[self.cfg.issuer.as_str()]);
        v.set_audience(&[self.cfg.audience.as_str()]);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        // The claims as they stand, so that the mapping can walk them.
        let data = decode::<serde_json::Value>(token, &ck.key, &v).map_err(|e| {
            use jsonwebtoken::errors::ErrorKind::*;
            OidcError::Invalid(match e.kind() {
                ExpiredSignature => "expired",
                ImmatureSignature => "not yet valid",
                InvalidIssuer => "wrong issuer",
                InvalidAudience => "wrong audience",
                InvalidSignature => "bad signature",
                _ => "invalid token",
            })
        })?;
        let claims = data.claims;
        let c = Claims::deserialize(&claims).map_err(|_| OidcError::Invalid("invalid token"))?;
        if let Some(t) = &c.typ {
            if !t.eq_ignore_ascii_case("Bearer") {
                return Err(OidcError::Invalid("not an access token"));
            }
        }
        let azp = c.azp.ok_or(OidcError::Invalid("missing azp"))?;
        if !self.cfg.allowed_clients.iter().any(|a| a == &azp) {
            return Err(OidcError::Invalid("client not allowed"));
        }
        let roles = c
            .resource_access
            .get(&self.cfg.role_client)
            .map(|r| Roles::from_names(r.roles.iter().map(|s| s.as_str())))
            .unwrap_or_default();
        if !roles.any() {
            return Ok(Verified { sub: c.sub, iat: c.iat, identity: Err(OidcError::NoRole) });
        }
        // Built at the first sign-in: tests change the lists of the clients
        // before that, never after.
        let map = self.map.get_or_init(|| built_in(&self.cfg));
        let decision = map.decide(&claims, header.typ.as_deref(), None, &Default::default()).map_err(|refused| {
            eprintln!("oidc: token refused: {refused}");
            OidcError::Invalid("invalid token")
        })?;
        let identity = Identity { sub: c.sub.clone(), preferred_username: c.preferred_username, azp, roles, exp: c.exp, decision };
        Ok(Verified { sub: c.sub, iat: c.iat, identity: Ok(identity) })
    }
}

/// True when the bearer looks like a JWT (three base64url segments, `eyJ` header).
pub fn looks_like_jwt(s: &str) -> bool {
    s.starts_with("eyJ") && s.bytes().filter(|b| *b == b'.').count() == 2
}

#[cfg(test)]
mod jwk_tests {
    use super::*;

    fn jwk(v: serde_json::Value) -> Option<(String, CachedKey)> {
        key_from_jwk(&serde_json::from_value(v).unwrap())
    }

    #[test]
    fn the_keys_address_is_https_unless_the_whole_provider_is_local() {
        let (far, local) = ("https://idp.example/realms/koval", "http://127.0.0.1:8180/realms/koval");
        for (issuer, uri) in [(far, "https://idp.example/certs"), (far, "https://keys.example/v2/keys?p=policy"), (local, "http://127.0.0.1:8180/certs"), (local, "https://idp.example/certs")] {
            assert!(jwks_uri_is_acceptable(issuer, uri), "{uri}");
        }
        for (issuer, uri) in [(far, "http://idp.example/certs"), (far, "http://127.0.0.1/certs"), (local, "http://idp.example/certs"), (far, "file:///etc/keys"), (far, "https://a@idp.example/certs"), (far, "/certs"), (far, "")] {
            assert!(!jwks_uri_is_acceptable(issuer, uri), "{uri}");
        }
    }

    #[test]
    fn only_p384_keys_are_accepted() {
        // Public-point values are not validated here beyond decoding; use real-looking base64url.
        let xy = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4v";
        assert!(jwk(serde_json::json!({"kty":"EC","crv":"P-256","kid":"a","x":xy,"y":xy})).is_none());
        assert!(jwk(serde_json::json!({"kty":"OKP","crv":"Ed25519","kid":"b","x":xy})).is_none());
        assert!(jwk(serde_json::json!({"kty":"EC","crv":"P-384","kid":"c","alg":"ES256","x":xy,"y":xy})).is_none());
        assert!(jwk(serde_json::json!({"kty":"EC","crv":"P-384","kid":"d","use":"enc","x":xy,"y":xy})).is_none());
        assert!(jwk(serde_json::json!({"kty":"EC","crv":"P-384","x":xy,"y":xy})).is_none(), "kid is required");
        assert!(jwk(serde_json::json!({"kty":"EC","crv":"P-384","kid":"e","alg":"ES384","x":xy,"y":xy})).is_some());
    }
}
