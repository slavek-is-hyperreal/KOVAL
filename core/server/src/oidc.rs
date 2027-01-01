//! OIDC resource-server side: validates the identity provider's tokens (JWT)
//! against a cached JWKS and asks the mapping (`rolemap`) who they name and
//! what they allow. Design: `docs/auth-keycloak.md`, `docs/roles.md`.
//!
//! The mapping, the keys and the time of the last question belong together
//! ([`Active`]): one check uses one of them from its begin to its end, and
//! another mapping replaces all of it at once.
//!
//! Verification is synchronous and uses only cached keys. Fetching keys is
//! async and happens in `OidcVerifier::prepare`, which a middleware calls
//! before the handlers run (a handler holds a std mutex and cannot await).

use crate::jwt::{self, Jwk, Key};
use crate::rolefile;
use crate::rolemap::{Algorithm, Decision, PluginActions, RoleMap, Today};
use koval_lang::text;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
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
    /// The role file (`KOVAL_ROLE_MAP`) as it was read. With one, only it says
    /// who comes in, and of the fields above only `issuer` is filled from it.
    pub role_file: Option<(PathBuf, RoleMap)>,
    /// Of the bytes that `role_file` was read from.
    pub role_digest: Option<koval_log::event::Digest>,
    /// `KOVAL_PUBLIC_URL`: what a service of an ID-token provider names as audience.
    pub public_url: Option<String>,
    /// What is only worth a line at start.
    pub warnings: Vec<String>,
}

fn list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Parses one allow-listed algorithm name.
///
/// Policy (docs/provenance.md, trust levels): 256-bit elliptic curves
/// (P-256 / ES256, Ed25519 / EdDSA) are treated as broken and are refused;
/// `none` and `HS*` are never allowed. RS256 is only for a provider whose entry
/// in the role file says so, never through this setting.
///
/// Extension point: ML-DSA-44/65/87 (RFC 9964 JOSE names) will be added here
/// and in `jwt` once Keycloak signs with them. Not implemented.
pub fn parse_alg(name: &str) -> Result<Algorithm, String> {
    let n = name.trim();
    let up = n.to_ascii_uppercase();
    if up == "NONE" || up.starts_with("HS") {
        return Err(format!("algorithm '{n}' is never allowed"));
    }
    match n {
        "ES384" => Ok(Algorithm::Es384),
        "ES256" | "EdDSA" | "Ed25519" => Err(format!("algorithm '{n}': 256-bit curves are not accepted; use ES384")),
        "RS256" => Err("algorithm 'RS256' is switched on only for one provider, in the role file (KOVAL_ROLE_MAP, \"sign_in_algs\"; docs/roles.md)".into()),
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
    let public_url = get("KOVAL_PUBLIC_URL").map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty());
    if let Some(path) = rolefile::configured(get)? {
        let (map, digest) = rolefile::load(&path, rolefile::ROOT, get("KOVAL_OIDC_ISSUER").as_deref()).map_err(|e| rolefile::both(&e))?;
        return Ok(OidcConfig { role_digest: Some(digest), ..with_role_file(path, map, public_url, get) });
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
    Ok(OidcConfig { issuer, audience, role_client, algs, service_clients, allowed_clients, cli_client_id, role_file: None, role_digest: None, public_url, warnings: Vec::new() })
}

/// The settings of a server with a role file: the file replaces the lists of
/// the environment, and a setting that no longer counts is named.
pub fn with_role_file(path: PathBuf, map: RoleMap, public_url: Option<String>, get: &dyn Fn(&str) -> Option<String>) -> OidcConfig {
    let public_url = public_url.map(|u| u.trim_end_matches('/').to_string()).filter(|u| !u.is_empty());
    let mut warnings: Vec<String> = map.warnings().iter().map(rolefile::both).collect();
    if map.services_need_address() && public_url.is_none() {
        warnings.push(rolefile::both(&text!("KOVAL_PUBLIC_URL is not set: no service of the role file can sign in, because its token must name that address")));
    }
    for name in ["KOVAL_OIDC_AUDIENCE", "KOVAL_OIDC_ALGS", "KOVAL_OIDC_CLI_CLIENT", "KOVAL_OIDC_CLIENTS", "KOVAL_OIDC_SERVICE_CLIENTS", "KOVAL_OIDC_ROLE_CLIENT"] {
        if get(name).is_some_and(|v| !v.trim().is_empty()) {
            warnings.push(rolefile::both(&text!("{name} is ignored: the role file says it now", name)));
        }
    }
    OidcConfig {
        issuer: map.issuer().to_string(),
        audience: String::new(),
        role_client: String::new(),
        algs: vec![map.algorithm()],
        service_clients: Vec::new(),
        allowed_clients: Vec::new(),
        cli_client_id: String::new(),
        role_file: Some((path, map)),
        role_digest: None,
        public_url,
        warnings,
    }
}

/// A token of the provider that is good in itself, whatever it allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// Who this is, which roles they have and what this request may do.
    pub decision: Decision,
    /// When the provider says it issued the token.
    pub iat: Option<u64>,
    /// Until when the token holds.
    pub exp: Option<u64>,
    /// What to call them in lists; only for display.
    pub shown_name: String,
    /// The name and address as the provider sent them: typed by a stranger.
    pub name: Option<String>,
    pub email: Option<String>,
    /// Only a literal `true` of the provider.
    pub email_verified: bool,
}

/// The mapping while no role file is configured.
pub(crate) fn built_in(cfg: &OidcConfig) -> RoleMap {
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
}

/// A time claim that is there must be a whole number; `null` is not.
fn time(claims: &Map<String, Value>, name: &str) -> Result<Option<u64>, OidcError> {
    claims.get(name).map(|v| v.as_u64().ok_or(OidcError::Invalid("invalid token"))).transpose()
}

fn text_of(claims: &Map<String, Value>, name: &str) -> Option<String> {
    claims.get(name).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(String::from)
}

#[derive(Deserialize)]
struct JwkSet {
    /// One entry that cannot be read does not take the others away.
    keys: Vec<Value>,
}

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Where the provider's keys come from, and the ones it gave. Only keys for
/// the one algorithm of this provider are kept.
struct KeySource {
    /// Exactly as the mapping names it.
    issuer: String,
    algorithm: Algorithm,
    http: reqwest::Client,
    /// The keys and when the provider gave them (never yet: `None`).
    keys: RwLock<(HashMap<String, Key>, Option<Instant>)>,
    jwks_uri: RwLock<Option<String>>,
    /// Serializes fetches (single flight) and remembers the last attempt.
    last_fetch: Arc<tokio::sync::Mutex<Option<Instant>>>,
}

/// A mapping with the keys of its provider.
struct Active {
    map: Arc<RoleMap>,
    source: Arc<KeySource>,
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
    active: RwLock<Arc<Active>>,
    clock: Clock,
    /// The last lines in the log about refused tokens and tokens without a
    /// list of roles: anybody with an account at the provider can send them.
    refused: Seldom,
    no_roles: Seldom,
}

/// At most once a minute.
#[derive(Default)]
struct Seldom(std::sync::atomic::AtomicU64);

impl Seldom {
    fn now(&self, seconds: u64) -> bool {
        let minute = seconds / 60;
        self.0.swap(minute, std::sync::atomic::Ordering::Relaxed) != minute
    }
}

impl KeySource {
    fn new(map: &RoleMap) -> Arc<KeySource> {
        // The keys belong to the issuer only when they come from the address it names (RFC 8725, 3.8).
        let http = reqwest::Client::builder()
            .use_preconfigured_tls(koval_tls::config())
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        Arc::new(KeySource {
            issuer: map.issuer().to_string(),
            algorithm: map.algorithm(),
            http,
            keys: Default::default(),
            jwks_uri: Default::default(),
            last_fetch: Default::default(),
        })
    }

    async fn fetch(&self) -> Result<HashMap<String, Key>, String> {
        let known = self.jwks_uri.read().unwrap().clone();
        let uri = match known {
            Some(u) => u,
            None => {
                // OpenID Connect Discovery 1.0, 4.1: a last slash of the issuer is taken away before.
                let doc: Value = self.get(&format!("{}/.well-known/openid-configuration", self.issuer.trim_end_matches('/'))).await?;
                if doc.get("issuer").and_then(|v| v.as_str()) != Some(self.issuer.as_str()) {
                    return Err("discovery names another issuer than the settings".into());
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
        let keys: HashMap<String, Key> =
            set.keys.into_iter().filter_map(|k| Jwk::deserialize(k).ok()).filter_map(|k| Key::from_jwk(&k, self.algorithm)).collect();
        if keys.is_empty() {
            let kind = match self.algorithm {
                Algorithm::Es384 => "P-384",
                Algorithm::Rs256 => "RSA of 2048 to 8192 bits",
            };
            tracing::error!("oidc: {uri} lists no key for {} ({kind}, with a kid): nobody can sign in", self.algorithm.name());
        }
        Ok(keys)
    }

    /// A JSON document from exactly this address, of a bounded size.
    async fn get<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let mut r = self.http.get(url).send().await.map_err(|e| match koval_tls::nothing_in_common(&e) {
            true => format!("{url}: {}", koval_tls::NOTHING_IN_COMMON),
            false => e.to_string(),
        })?;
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
        let map = cfg.role_file.as_ref().map(|f| f.1.clone()).unwrap_or_else(|| built_in(&cfg));
        let source = KeySource::new(&map);
        OidcVerifier { cfg, active: RwLock::new(Arc::new(Active { map: Arc::new(map), source })), clock, refused: Default::default(), no_roles: Default::default() }
    }

    /// The settings of the start; the mapping may be another one since.
    #[cfg(test)]
    pub fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    fn active(&self) -> Arc<Active> {
        self.active.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Tests only: these keys, as if the provider had just given them.
    #[cfg(test)]
    pub(crate) fn give_keys(&self, keys: &[Value]) {
        let source = self.active().source.clone();
        let taken = keys.iter().filter_map(|k| Key::from_jwk(&Jwk::deserialize(k).unwrap(), source.algorithm)).collect();
        *source.keys.write().unwrap() = (taken, Some((self.clock)()));
    }

    /// The mapping in force now.
    pub fn map(&self) -> Arc<RoleMap> {
        self.active().map.clone()
    }

    /// Puts another mapping in force. With the same issuer and algorithm the
    /// keys stay; else nothing of the old provider does, and a question to it
    /// that is still under way ends in a place that nobody reads any more.
    pub fn set_map(&self, map: RoleMap) {
        let mut active = self.active.write().unwrap_or_else(|e| e.into_inner());
        let same = active.source.issuer == map.issuer() && active.source.algorithm == map.algorithm();
        let source = if same { active.source.clone() } else { KeySource::new(&map) };
        *active = Arc::new(Active { map: Arc::new(map), source });
    }

    /// Makes sure the key for `token`'s `kid` is cached, asking the provider
    /// when it is unknown or was given more than `JWKS_FRESH` ago. At most one
    /// fetch per `JWKS_MIN_REFETCH` for the whole process, whatever the cause
    /// and also after a failure, so a flood of bogus `kid`s cannot hammer
    /// Keycloak. Tokens with a disallowed algorithm or without `kid` never
    /// trigger a fetch.
    pub async fn prepare(&self, token: &str) {
        let Some(h) = jwt::header(token) else { return };
        let source = self.active().source.clone();
        if h.alg != source.algorithm.name() {
            return;
        }
        let Some(kid) = h.kid else { return };
        let mut last = match self.have(&source, &kid) {
            Have::Fresh => return,
            // One request asks; the others go on with the key they have, so a
            // provider that hangs does not hold up everybody.
            Have::Old => match source.last_fetch.clone().try_lock_owned() {
                Ok(l) => l,
                Err(_) => return,
            },
            Have::No => source.last_fetch.clone().lock_owned().await,
        };
        // Another request may have fetched while this one waited for the lock.
        if self.have(&source, &kid) == Have::Fresh {
            return;
        }
        let now = (self.clock)();
        if last.is_some_and(|t| now.saturating_duration_since(t) < JWKS_MIN_REFETCH) {
            return;
        }
        *last = Some(now);
        // A task of its own: a client that hangs up does not stop the fetch it
        // caused, or somebody could keep new keys away from the server.
        let fetch = tokio::spawn(async move {
            match source.fetch().await {
                Ok(map) => *source.keys.write().unwrap() = (map, Some(now)),
                Err(e) => tracing::error!("oidc: JWKS fetch failed: {e}"),
            }
            drop(last);
        });
        if let Err(e) = fetch.await {
            tracing::error!("oidc: JWKS fetch failed: {e}");
        }
    }

    /// The key of this `kid`, unless the provider gave it too long ago.
    fn key(&self, source: &KeySource, kid: &str) -> Option<(Key, Duration)> {
        let keys = source.keys.read().unwrap();
        let age = (self.clock)().saturating_duration_since(keys.1?);
        keys.0.get(kid).filter(|_| age < JWKS_KEEP).map(|k| (k.clone(), age))
    }

    fn have(&self, source: &KeySource, kid: &str) -> Have {
        match self.key(source, kid) {
            Some((_, age)) if age < JWKS_FRESH => Have::Fresh,
            Some(_) => Have::Old,
            None => Have::No,
        }
    }

    /// Validates `token` against the cached keys and the mapping in force.
    /// Pure and synchronous. Without any plugin.
    #[cfg(test)]
    pub fn read(&self, token: &str) -> Result<Verified, OidcError> {
        self.read_with(token, &PluginActions::new())
    }

    /// [`Self::read`] with the actions of the enabled plugins.
    pub fn read_with(&self, token: &str, plugins: &PluginActions) -> Result<Verified, OidcError> {
        let active = self.active();
        let (map, source) = (&active.map, &active.source);
        let no = |why| Err(OidcError::Invalid(why));
        let Some(header) = jwt::header(token) else { return no("malformed token") };
        // The mapping says what this provider signs with; `none` and HS* have no name there.
        if header.alg != source.algorithm.name() {
            return no("algorithm not allowed");
        }
        let Some(kid) = header.kid else { return no("missing kid") };
        let Some((key, _)) = self.key(source, &kid) else { return no("unknown key") };
        let claims = jwt::claims(token, &key).map_err(OidcError::Invalid)?;

        let now = u64::try_from(crate::clock::unix_now()).unwrap_or(0);
        let (exp, nbf, iat) = (time(&claims, "exp")?, time(&claims, "nbf")?, time(&claims, "iat")?);
        let Some(exp) = exp else { return no("invalid token") };
        if exp.saturating_add(CLOCK_SKEW_S) <= now {
            return no("expired");
        }
        if nbf.is_some_and(|t| t > now.saturating_add(CLOCK_SKEW_S)) {
            return no("not yet valid");
        }
        // Issuer, audience, program and person: the mapping.
        let claims = Value::Object(claims);
        let decision = map.decide(&claims, header.typ.as_deref(), self.cfg.public_url.as_deref(), plugins).map_err(|refused| {
            if self.refused.now(now) {
                tracing::warn!("oidc: token refused: {refused} (told once a minute)");
            }
            OidcError::Invalid(refused.reason())
        })?;
        if self.cfg.role_file.is_some() && decision.roles_missing() && map.reads_roles() && self.no_roles.now(now) {
            tracing::warn!("oidc: a good token had no list of roles where \"roles_at\" of the role file says (told once a minute)");
        }
        let claims = claims.as_object().expect("made above");
        let email = text_of(claims, "email");
        let email_verified = claims.get("email_verified") == Some(&Value::Bool(true));
        let name = text_of(claims, "name").or_else(|| text_of(claims, "preferred_username"));
        let shown_name = text_of(claims, "preferred_username")
            .or_else(|| email.clone().filter(|_| email_verified))
            .map(|n| crate::passes::clean_name(&n).trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| decision.subject().to_string());
        Ok(Verified { decision, iat, exp: Some(exp), shown_name, name, email, email_verified })
    }
}

/// True when the bearer looks like a JWT (three base64url segments, `eyJ` header).
pub fn looks_like_jwt(s: &str) -> bool {
    s.starts_with("eyJ") && s.bytes().filter(|b| *b == b'.').count() == 2
}

#[cfg(test)]
mod jwk_tests {
    use super::*;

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
}
