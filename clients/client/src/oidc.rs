//! OIDC client side for Keycloak: device authorization grant (RFC 8628) with
//! PKCE S256 (RFC 7636), refresh, revocation and client credentials.
//!
//! This module never prints and never prompts. The front end shows
//! `verification_uri_complete` and `user_code` from [`DeviceAuthorization`].

use crate::error::{ErrorCode, KovalError};
use crate::lang::{self, Text};
use crate::redirect::{self, Setting};
use crate::text;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Public client used by the CLI; it requires PKCE.
pub const CLI_CLIENT_ID: &str = "koval-cli";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// Seconds added to the polling interval on `slow_down` (RFC 8628 3.5).
pub const SLOW_DOWN_STEP_S: u64 = 5;
/// A cached access token is refreshed this long before it expires.
const EXPIRY_MARGIN_S: u64 = 30;

#[derive(Clone)]
pub struct OidcSettings {
    pub issuer: String,
    pub client_id: String,
    pub scope: String,
    /// Only for confidential clients (the panel's App Server); sent to the
    /// identity provider and nowhere else.
    pub client_secret: Option<String>,
}

impl std::fmt::Debug for OidcSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcSettings")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("scope", &self.scope)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl OidcSettings {
    /// From `KOVAL_OIDC_ISSUER` (None when unset).
    pub fn from_env() -> Option<Self> {
        Self::from_lookup(&|k| std::env::var(k).ok())
    }

    /// Settings for an already validated issuer URL.
    pub fn for_issuer(issuer: &str) -> Self {
        OidcSettings { issuer: issuer.trim_end_matches('/').to_string(), client_id: CLI_CLIENT_ID.into(), scope: "openid".into(), client_secret: None }
    }

    /// The same, for another client id.
    pub fn client(mut self, client_id: String) -> Self {
        self.client_id = client_id;
        self
    }

    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let issuer = get("KOVAL_OIDC_ISSUER")?.trim().trim_end_matches('/').to_string();
        if issuer.is_empty() {
            return None;
        }
        Some(OidcSettings { issuer, client_id: CLI_CLIENT_ID.into(), scope: "openid".into(), client_secret: None })
    }
}

fn err(code: ErrorCode, msg: impl Into<Text>) -> KovalError {
    KovalError::new(code, msg)
}

fn net(e: reqwest::Error) -> KovalError {
    let lasting = crate::error::is_lasting(&e);
    err(ErrorCode::Network, text!("identity provider request failed: {e}", e)).lasting_if(lasting)
}

pub fn http_client() -> Result<Client, KovalError> {
    redirect::client()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| err(ErrorCode::Network, text!("cannot build http client: {e}", e)))
}

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub token_endpoint: String,
    pub device_authorization_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
}

pub fn discover(http: &Client, issuer: &str) -> Result<Discovery, KovalError> {
    let url = format!("{issuer}/.well-known/openid-configuration");
    let resp = redirect::refuse(http.get(&url).send().map_err(net)?, Setting::Issuer)?;
    if !resp.status().is_success() {
        return Err(err(ErrorCode::Network, text!("OIDC discovery failed: HTTP {status}", status = resp.status().as_u16())));
    }
    let d: Discovery = resp.json().map_err(|e| err(ErrorCode::BadResponse, text!("bad discovery document: {e}", e)))?;
    if d.issuer != issuer {
        return Err(err(ErrorCode::BadResponse, text!("discovery issuer does not match KOVAL_OIDC_ISSUER")));
    }
    Ok(d)
}

// ---- PKCE ----

pub fn pkce_challenge(verifier: &str) -> String {
    B64.encode(Sha256::digest(verifier.as_bytes()))
}

/// 32 random bytes, base64url: a 43-character verifier (RFC 7636 4.1).
pub fn pkce_verifier() -> Result<String, KovalError> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| err(ErrorCode::LocalIo, text!("no system randomness: {e}", e)))?;
    Ok(B64.encode(b))
}

// ---- stored session ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredSession {
    pub issuer: String,
    pub client_id: String,
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub access_expires_at: u64,
}

/// `$KOVAL_OIDC_SESSION` else `oidc-session.json` next to the config file.
pub fn session_path() -> PathBuf {
    if let Ok(p) = std::env::var("KOVAL_OIDC_SESSION") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    crate::Config::file_path().with_file_name("oidc-session.json")
}

pub fn load_session(path: &Path) -> Option<StoredSession> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Writes the session with mode 0600 from the first byte (no chmod race),
/// through a temporary file and an atomic rename.
pub fn save_session(path: &Path, s: &StoredSession) -> Result<(), KovalError> {
    let io = |what: Text| err(ErrorCode::LocalIo, what);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(text!("cannot create config directory: {io}", io = lang::io(&e))))?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let json = serde_json::to_string_pretty(s).map_err(|e| err(ErrorCode::LocalIo, e.to_string()))?;
    {
        use std::io::Write;
        let mut f = opts.open(&tmp).map_err(|e| io(text!("cannot write session file: {io}", io = lang::io(&e))))?;
        f.write_all(json.as_bytes()).map_err(|e| io(text!("cannot write session file: {io}", io = lang::io(&e))))?;
        f.sync_all().map_err(|e| io(text!("cannot write session file: {io}", io = lang::io(&e))))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| io(text!("cannot store session file: {io}", io = lang::io(&e))))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---- token endpoint ----

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct OAuthError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

enum TokenReply {
    Ok(TokenResponse),
    Err(OAuthError),
}

/// The form fields that identify the client, with the secret of a confidential one.
fn client_fields(s: &OidcSettings) -> Vec<(&str, &str)> {
    let mut v = vec![("client_id", s.client_id.as_str())];
    if let Some(secret) = &s.client_secret {
        v.push(("client_secret", secret.as_str()));
    }
    v
}

fn post_form(http: &Client, s: &OidcSettings, url: &str, form: &[(&str, &str)]) -> Result<TokenReply, KovalError> {
    let resp = http.post(url).form(&[form, &client_fields(s)].concat()).send().map_err(net)?;
    let resp = redirect::refuse(resp, Setting::Issuer)?;
    let status = resp.status();
    let body = resp.text().map_err(net)?;
    if status.is_success() {
        let t: TokenResponse = serde_json::from_str(&body).map_err(|e| err(ErrorCode::BadResponse, text!("bad token response: {e}", e)))?;
        return Ok(TokenReply::Ok(t));
    }
    match serde_json::from_str::<OAuthError>(&body) {
        Ok(e) => Ok(TokenReply::Err(e)),
        Err(_) => Err(err(ErrorCode::Infra, text!("identity provider returned HTTP {status}", status = status.as_u16()))),
    }
}

fn describe(e: &OAuthError) -> String {
    match &e.error_description {
        Some(d) => format!("{}: {}", e.error, d),
        None => e.error.clone(),
    }
}

// ---- device flow ----

#[derive(Debug, Clone)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
    /// PKCE verifier; stays on this machine and goes only to the token endpoint.
    pub code_verifier: String,
}

#[derive(Debug, Deserialize)]
struct DeviceReply {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
}

/// Step 1 of the device flow. The request carries the PKCE challenge, which
/// the `koval-cli` client requires.
pub fn start_device_authorization(http: &Client, s: &OidcSettings) -> Result<DeviceAuthorization, KovalError> {
    let d = discover(http, &s.issuer)?;
    let url = d.device_authorization_endpoint.ok_or_else(|| err(ErrorCode::BadResponse, text!("the identity provider has no device authorization endpoint")))?;
    let verifier = pkce_verifier()?;
    let challenge = pkce_challenge(&verifier);
    let resp = http
        .post(&url)
        .form(&[client_fields(s), vec![("scope", s.scope.as_str()), ("code_challenge", challenge.as_str()), ("code_challenge_method", "S256")]].concat())
        .send()
        .map_err(net)?;
    let resp = redirect::refuse(resp, Setting::Issuer)?;
    let status = resp.status();
    let body = resp.text().map_err(net)?;
    if !status.is_success() {
        let detail = serde_json::from_str::<OAuthError>(&body).map(|e| describe(&e)).unwrap_or_else(|_| format!("HTTP {}", status.as_u16()));
        return Err(err(ErrorCode::AccessDenied, text!("device authorization refused: {detail}", detail)));
    }
    let r: DeviceReply = serde_json::from_str(&body).map_err(|e| err(ErrorCode::BadResponse, text!("bad device authorization response: {e}", e)))?;
    Ok(DeviceAuthorization {
        device_code: r.device_code,
        user_code: r.user_code,
        verification_uri: r.verification_uri,
        verification_uri_complete: r.verification_uri_complete,
        expires_in: r.expires_in,
        interval: r.interval.unwrap_or(5).max(1),
        code_verifier: verifier,
    })
}

/// Answer to one poll of the token endpoint.
#[derive(Debug)]
pub enum DevicePoll {
    /// Not approved yet: ask again after the interval.
    Pending,
    /// Not approved yet, and the interval must grow by [`SLOW_DOWN_STEP_S`].
    SlowDown,
    Approved(StoredSession),
}

/// Asks the token endpoint once. A denied or expired login is an error. For
/// callers that wait in their own way (the panel's async sessions).
pub fn poll_device_once(http: &Client, s: &OidcSettings, token_endpoint: &str, a: &DeviceAuthorization) -> Result<DevicePoll, KovalError> {
    let form = [("grant_type", DEVICE_GRANT), ("device_code", a.device_code.as_str()), ("code_verifier", a.code_verifier.as_str())];
    match post_form(http, s, token_endpoint, &form)? {
        TokenReply::Ok(t) => session_from(s, t, None).map(DevicePoll::Approved),
        TokenReply::Err(e) => match e.error.as_str() {
            "authorization_pending" => Ok(DevicePoll::Pending),
            "slow_down" => Ok(DevicePoll::SlowDown),
            "access_denied" => Err(err(ErrorCode::AccessDenied, text!("the login was denied"))),
            "expired_token" => Err(err(ErrorCode::DeviceCodeExpired, text!("the login code expired before it was approved"))),
            _ => Err(err(ErrorCode::AccessDenied, text!("login failed: {why}", why = describe(&e)))),
        },
    }
}

/// Step 2: polls until the user approves, denies, or the code expires.
/// `sleep` is injected so tests do not wait; elapsed time is the sum of the
/// sleeps. `authorization_pending` continues, `slow_down` adds 5 s.
pub fn poll_device_token(
    http: &Client,
    s: &OidcSettings,
    a: &DeviceAuthorization,
    sleep: &mut dyn FnMut(Duration),
) -> Result<StoredSession, KovalError> {
    let d = discover(http, &s.issuer)?;
    let mut interval = a.interval;
    let mut elapsed = 0u64;
    loop {
        sleep(Duration::from_secs(interval));
        elapsed += interval;
        match poll_device_once(http, s, &d.token_endpoint, a)? {
            DevicePoll::Approved(session) => return Ok(session),
            DevicePoll::Pending => {}
            DevicePoll::SlowDown => interval += SLOW_DOWN_STEP_S,
        }
        if elapsed >= a.expires_in {
            return Err(err(ErrorCode::DeviceCodeExpired, text!("the login code expired before it was approved")));
        }
    }
}

fn session_from(s: &OidcSettings, t: TokenResponse, old_refresh: Option<&str>) -> Result<StoredSession, KovalError> {
    // Keycloak may rotate refresh tokens; keep the old one only if no new one came.
    let refresh = t
        .refresh_token
        .or_else(|| old_refresh.map(|r| r.to_string()))
        .ok_or_else(|| err(ErrorCode::BadResponse, text!("the identity provider returned no refresh token (is offline access / refresh enabled for the client?)")))?;
    Ok(StoredSession {
        issuer: s.issuer.clone(),
        client_id: s.client_id.clone(),
        refresh_token: refresh,
        access_expires_at: now_unix() + t.expires_in.unwrap_or(60),
        access_token: Some(t.access_token),
    })
}

/// Returns a valid access token from the stored session, refreshing and
/// persisting it (including a rotated refresh token) when needed. Never starts
/// a login: without a session for this issuer and client it returns `None`, and
/// a rejected refresh yields `KV-A0011`.
pub fn access_token_from_session(http: &Client, s: &OidcSettings, path: &Path) -> Result<Option<String>, KovalError> {
    let Some(mut sess) = load_session(path) else { return Ok(None) };
    if sess.issuer != s.issuer || sess.client_id != s.client_id {
        return Ok(None);
    }
    if let Some(t) = fresh_access_token(&sess) {
        return Ok(Some(t.to_string()));
    }
    sess = refresh_session(http, s, &sess)?;
    save_session(path, &sess)?;
    Ok(sess.access_token)
}

/// A new access token (and the rotated refresh token) for `sess`. A session
/// the provider no longer accepts yields `KV-A0011`.
pub fn refresh_session(http: &Client, s: &OidcSettings, sess: &StoredSession) -> Result<StoredSession, KovalError> {
    let d = discover(http, &s.issuer)?;
    match post_form(http, s, &d.token_endpoint, &[("grant_type", "refresh_token"), ("refresh_token", &sess.refresh_token)])? {
        TokenReply::Ok(t) => session_from(s, t, Some(&sess.refresh_token)),
        TokenReply::Err(e) if e.error == "invalid_grant" => {
            Err(err(ErrorCode::LoginRequired, text!("the stored login expired or was revoked")).with_hint("Run: koval login"))
        }
        // These answers come again however often one asks (RFC 6749, 5.2);
        // any other may be a provider that is in trouble.
        TokenReply::Err(e) => {
            let lasting = ["invalid_client", "unauthorized_client", "invalid_scope", "unsupported_grant_type", "invalid_request"].contains(&e.error.as_str());
            Err(err(ErrorCode::Infra, text!("token refresh failed: {why}", why = describe(&e))).lasting_if(lasting))
        }
    }
}

/// The session's access token, unless it is about to expire.
pub fn fresh_access_token(sess: &StoredSession) -> Option<&str> {
    sess.access_token.as_deref().filter(|_| sess.access_expires_at > now_unix() + EXPIRY_MARGIN_S)
}

/// Revokes the refresh token at the provider.
pub fn revoke_session(http: &Client, s: &OidcSettings, sess: &StoredSession) -> Result<(), KovalError> {
    let d = discover(http, &s.issuer)?;
    let url = d.revocation_endpoint.ok_or_else(|| err(ErrorCode::BadResponse, text!("the identity provider has no revocation endpoint")))?;
    let form = [client_fields(s), vec![("token", sess.refresh_token.as_str()), ("token_type_hint", "refresh_token")]].concat();
    let resp = redirect::refuse(http.post(&url).form(&form).send().map_err(net)?, Setting::Issuer)?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(err(ErrorCode::Infra, text!("revocation failed: HTTP {status}", status = resp.status().as_u16())))
    }
}

/// Revokes the stored refresh token at the provider and deletes the session
/// file. Returns whether a session existed. The file is removed even when the
/// provider cannot be reached; that case is reported as an error afterwards.
pub fn logout(http: &Client, s: &OidcSettings, path: &Path) -> Result<bool, KovalError> {
    let Some(sess) = load_session(path) else { return Ok(false) };
    let revoke = revoke_session(http, s, &sess);
    std::fs::remove_file(path).map_err(|e| err(ErrorCode::LocalIo, text!("cannot delete session file: {e}", e = lang::io(&e))))?;
    revoke.map(|_| true).map_err(|e| KovalError::new(e.code, text!("local session removed, but the server-side revoke failed: {message_text}", message_text = e.message_text())))
}

// ---- client credentials ----

pub struct CachedAccess {
    pub token: String,
    pub expires_at: u64,
}

/// Fetches an access token with client credentials. The secret was read from a
/// file by the caller; it is sent only in the POST body.
pub fn client_credentials(http: &Client, issuer: &str, client_id: &str, secret: &str) -> Result<CachedAccess, KovalError> {
    let s = OidcSettings { issuer: issuer.into(), client_id: client_id.into(), scope: String::new(), client_secret: Some(secret.into()) };
    let d = discover(http, issuer)?;
    match post_form(http, &s, &d.token_endpoint, &[("grant_type", "client_credentials")])? {
        TokenReply::Ok(t) => Ok(CachedAccess { token: t.access_token, expires_at: now_unix() + t.expires_in.unwrap_or(60) }),
        TokenReply::Err(e) => Err(err(ErrorCode::Unauthorized, text!("client credentials rejected: {why}", why = describe(&e)))),
    }
}

pub fn cached_is_fresh(c: &CachedAccess) -> bool {
    c.expires_at > now_unix() + EXPIRY_MARGIN_S
}

/// Reads the client secret from a file (first line, trimmed).
pub fn read_secret_file(path: &str) -> Result<String, KovalError> {
    let s = std::fs::read_to_string(path).map_err(|e| err(ErrorCode::LocalIo, text!("cannot read KOVAL_OIDC_CLIENT_SECRET_FILE: {e}", e = lang::io(&e))))?;
    let s = s.lines().next().unwrap_or("").trim().to_string();
    if s.is_empty() {
        return Err(err(ErrorCode::LocalIo, text!("KOVAL_OIDC_CLIENT_SECRET_FILE is empty")));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::{DeviceFlow, ServiceAccount, TokenSource};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Handler = dyn Fn(&str, &str, &str, usize) -> (u16, String) + Send + Sync;

    /// Minimal blocking HTTP server on 127.0.0.1 for the identity-provider side.
    struct Mock {
        base: String,
        log: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl Mock {
        fn start(h: Box<Handler>) -> Mock {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", l.local_addr().unwrap());
            let log: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
            let (b2, l2) = (base.clone(), log.clone());
            std::thread::spawn(move || {
                for conn in l.incoming() {
                    let Ok(mut c) = conn else { break };
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let (head_end, clen) = loop {
                        let n = c.read(&mut tmp).unwrap_or(0);
                        if n == 0 {
                            break (0, 0);
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let cl = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0usize);
                            break (p + 4, cl);
                        }
                    };
                    if head_end == 0 {
                        continue;
                    }
                    while buf.len() < head_end + clen {
                        let n = c.read(&mut tmp).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                    let nth = {
                        let mut g = l2.lock().unwrap();
                        let n = g.iter().filter(|(p, _)| *p == path).count();
                        g.push((path.clone(), body.clone()));
                        n
                    };
                    let (st, out) = h(&b2, &path, &body, nth);
                    let _ = write!(c, "HTTP/1.1 {st} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
                }
            });
            Mock { base, log }
        }
        fn hits(&self, path: &str) -> Vec<String> {
            self.log.lock().unwrap().iter().filter(|(p, _)| p == path).map(|(_, b)| b.clone()).collect()
        }
    }

    fn disc(base: &str) -> String {
        format!(
            r#"{{"issuer":"{base}","token_endpoint":"{base}/token","device_authorization_endpoint":"{base}/device","revocation_endpoint":"{base}/revoke"}}"#
        )
    }

    fn settings(m: &Mock) -> OidcSettings {
        OidcSettings { issuer: m.base.clone(), client_id: CLI_CLIENT_ID.into(), scope: "openid".into(), client_secret: None }
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("koval-client-oidc-{}-{}", tag, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn form(body: &str, key: &str) -> Option<String> {
        body.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.replace("%3A", ":").to_string()))
    }

    #[test]
    fn pkce_matches_rfc7636_appendix_b() {
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let v = pkce_verifier().unwrap();
        assert_eq!(v.len(), 43);
        assert!(v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
        assert_ne!(v, pkce_verifier().unwrap());
    }

    #[test]
    fn device_authorization_sends_pkce_and_poll_sends_verifier() {
        let m = Mock::start(Box::new(|base, path, _b, nth| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            "/device" => (200, format!(r#"{{"device_code":"dc","user_code":"ABCD-EFGH","verification_uri":"{base}/activate","verification_uri_complete":"{base}/activate?user_code=ABCD-EFGH","expires_in":600,"interval":5}}"#)),
            "/token" => match nth {
                0 | 2 => (400, r#"{"error":"authorization_pending"}"#.into()),
                1 => (400, r#"{"error":"slow_down"}"#.into()),
                _ => (200, r#"{"access_token":"at","refresh_token":"rt","expires_in":300}"#.into()),
            },
            _ => (404, "{}".into()),
        }));
        let s = settings(&m);
        let http = http_client().unwrap();
        let a = start_device_authorization(&http, &s).unwrap();
        assert_eq!(a.user_code, "ABCD-EFGH");
        assert!(a.verification_uri_complete.as_deref().unwrap().contains("user_code=ABCD-EFGH"));
        let dev = &m.hits("/device")[0];
        assert_eq!(form(dev, "client_id").as_deref(), Some("koval-cli"));
        assert_eq!(form(dev, "code_challenge_method").as_deref(), Some("S256"));
        assert_eq!(form(dev, "code_challenge").unwrap(), pkce_challenge(&a.code_verifier));
        assert!(!dev.contains(&a.code_verifier), "the verifier must not be sent with the challenge");

        let mut sleeps = Vec::new();
        let sess = poll_device_token(&http, &s, &a, &mut |d| sleeps.push(d.as_secs())).unwrap();
        // pending, slow_down (+5), pending, ok
        assert_eq!(sleeps, vec![5, 5, 10, 10]);
        assert_eq!(sess.refresh_token, "rt");
        let polls = m.hits("/token");
        assert_eq!(polls.len(), 4);
        for p in &polls {
            assert_eq!(form(p, "code_verifier").unwrap(), a.code_verifier);
            assert_eq!(form(p, "device_code").as_deref(), Some("dc"));
            assert_eq!(form(p, "grant_type").unwrap(), "urn:ietf:params:oauth:grant-type:device_code");
        }
    }

    fn poll_with(err_body: &'static str, expires_in: u64) -> KovalError {
        let m = Mock::start(Box::new(move |base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            _ => (400, err_body.into()),
        }));
        let a = DeviceAuthorization { device_code: "dc".into(), user_code: "U".into(), verification_uri: "v".into(), verification_uri_complete: None, expires_in, interval: 5, code_verifier: "v".into() };
        poll_device_token(&http_client().unwrap(), &settings(&m), &a, &mut |_| {}).unwrap_err()
    }

    #[test]
    fn poll_terminal_errors_have_distinct_codes() {
        assert_eq!(poll_with(r#"{"error":"access_denied"}"#, 600).code, ErrorCode::AccessDenied);
        assert_eq!(poll_with(r#"{"error":"expired_token"}"#, 600).code, ErrorCode::DeviceCodeExpired);
        // pending forever: the local deadline ends the loop without real waiting
        assert_eq!(poll_with(r#"{"error":"authorization_pending"}"#, 20).code, ErrorCode::DeviceCodeExpired);
    }

    #[test]
    fn session_file_is_private_and_refresh_rotates_the_token() {
        let m = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            "/token" => (200, r#"{"access_token":"at2","refresh_token":"rt2","expires_in":300}"#.into()),
            _ => (404, "{}".into()),
        }));
        let s = settings(&m);
        let dir = tmpdir("refresh");
        let path = dir.join("oidc-session.json");
        let old = StoredSession { issuer: s.issuer.clone(), client_id: s.client_id.clone(), refresh_token: "rt1".into(), access_token: Some("at1".into()), access_expires_at: 1 };
        save_session(&path, &old).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let http = http_client().unwrap();
        let t = access_token_from_session(&http, &s, &path).unwrap();
        assert_eq!(t.as_deref(), Some("at2"));
        assert_eq!(form(&m.hits("/token")[0], "refresh_token").as_deref(), Some("rt1"));
        let stored = load_session(&path).unwrap();
        assert_eq!(stored.refresh_token, "rt2", "rotated refresh token must be persisted");
        // second call: access token still fresh, no network
        let t = access_token_from_session(&http, &s, &path).unwrap();
        assert_eq!(t.as_deref(), Some("at2"));
        assert_eq!(m.hits("/token").len(), 1);
        // through the TokenSource interface
        let df = DeviceFlow::new(Some(s.clone()), path.clone());
        assert_eq!(df.token().unwrap(), "at2");
        // another issuer's session is not used
        let other = OidcSettings { issuer: "http://127.0.0.1:1".into(), ..s.clone() };
        assert_eq!(access_token_from_session(&http, &other, &path).unwrap(), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejected_refresh_token_means_login_required_and_no_session_means_no_token() {
        let m = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            _ => (400, r#"{"error":"invalid_grant","error_description":"Token is not active"}"#.into()),
        }));
        let s = settings(&m);
        let dir = tmpdir("grant");
        let path = dir.join("oidc-session.json");
        save_session(&path, &StoredSession { issuer: s.issuer.clone(), client_id: s.client_id.clone(), refresh_token: "dead".into(), access_token: None, access_expires_at: 0 }).unwrap();
        let e = access_token_from_session(&http_client().unwrap(), &s, &path).unwrap_err();
        assert_eq!(e.code, ErrorCode::LoginRequired);
        let _ = std::fs::remove_file(&path);
        let df = DeviceFlow::new(Some(s), path);
        assert_eq!(df.token().unwrap_err().code, ErrorCode::NoToken);
        assert_eq!(DeviceFlow::new(None, PathBuf::from("/x")).token().unwrap_err().code, ErrorCode::NoToken);
    }

    #[test]
    fn a_refused_refresh_is_not_taken_for_an_outage() {
        for (error, temporary) in [("invalid_client", false), ("unauthorized_client", false), ("invalid_scope", false), ("temporarily_unavailable", true), ("server_error", true)] {
            let m = Mock::start(Box::new(move |base, path, _b, _n| match path {
                "/.well-known/openid-configuration" => (200, disc(base)),
                _ => (400, format!(r#"{{"error":"{error}"}}"#)),
            }));
            let s = settings(&m);
            let sess = StoredSession { issuer: s.issuer.clone(), client_id: s.client_id.clone(), refresh_token: "rt".into(), access_token: None, access_expires_at: 0 };
            let e = refresh_session(&http_client().unwrap(), &s, &sess).unwrap_err();
            assert_eq!(e.is_temporary(), temporary, "{error}");
        }
    }

    #[test]
    fn logout_revokes_and_deletes_even_when_revoke_fails() {
        let m = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            "/revoke" => (200, "{}".into()),
            _ => (404, "{}".into()),
        }));
        let s = settings(&m);
        let dir = tmpdir("logout");
        let path = dir.join("oidc-session.json");
        let sess = StoredSession { issuer: s.issuer.clone(), client_id: s.client_id.clone(), refresh_token: "rt9".into(), access_token: None, access_expires_at: 0 };
        save_session(&path, &sess).unwrap();
        assert!(logout(&http_client().unwrap(), &s, &path).unwrap());
        assert_eq!(form(&m.hits("/revoke")[0], "token").as_deref(), Some("rt9"));
        assert_eq!(form(&m.hits("/revoke")[0], "token_type_hint").as_deref(), Some("refresh_token"));
        assert!(!path.exists());
        assert!(!logout(&http_client().unwrap(), &s, &path).unwrap(), "nothing to log out");

        let m2 = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            _ => (500, "{}".into()),
        }));
        let s2 = settings(&m2);
        save_session(&path, &sess).unwrap();
        let e = logout(&http_client().unwrap(), &s2, &path).unwrap_err();
        assert_eq!(e.code, ErrorCode::Infra);
        assert!(!path.exists(), "local session is removed regardless");
    }

    #[test]
    fn service_account_reads_secret_from_file_and_caches() {
        let m = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            "/token" => (200, r#"{"access_token":"sa-token","expires_in":300}"#.into()),
            _ => (404, "{}".into()),
        }));
        let dir = tmpdir("sa");
        let f = dir.join("secret");
        std::fs::write(&f, "s3cr3t-value\n").unwrap();
        let sa = ServiceAccount::new(Some(m.base.clone()), Some("ci-bot".into()), Some(f.display().to_string()));
        assert_eq!(sa.token().unwrap(), "sa-token");
        assert_eq!(sa.token().unwrap(), "sa-token");
        let hits = m.hits("/token");
        assert_eq!(hits.len(), 1, "second call served from cache");
        assert_eq!(form(&hits[0], "grant_type").as_deref(), Some("client_credentials"));
        assert_eq!(form(&hits[0], "client_id").as_deref(), Some("ci-bot"));
        assert_eq!(form(&hits[0], "client_secret").as_deref(), Some("s3cr3t-value"));
        // a missing or empty secret file is an error, not a silent fall-through
        let bad = ServiceAccount::new(Some(m.base.clone()), Some("ci-bot".into()), Some(dir.join("nope").display().to_string()));
        assert_eq!(bad.token().unwrap_err().code, ErrorCode::LocalIo);
        std::fs::write(&f, "\n").unwrap();
        assert!(read_secret_file(&f.display().to_string()).is_err());
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn discovery_with_wrong_issuer_is_refused() {
        let m = Mock::start(Box::new(|_base, _p, _b, _n| (200, disc("http://evil.example"))));
        assert_eq!(discover(&http_client().unwrap(), &m.base).unwrap_err().code, ErrorCode::BadResponse);
    }

    #[test]
    fn settings_from_lookup() {
        assert!(OidcSettings::from_lookup(&|_| None).is_none());
        let s = OidcSettings::from_lookup(&|k| (k == "KOVAL_OIDC_ISSUER").then(|| "http://127.0.0.1:8180/realms/koval/".to_string())).unwrap();
        assert_eq!(s.issuer, "http://127.0.0.1:8180/realms/koval");
        assert_eq!(s.client_id, "koval-cli");
    }

    #[test]
    fn confidential_client_sends_its_secret_and_never_prints_it() {
        let m = Mock::start(Box::new(|base, path, _b, _n| match path {
            "/.well-known/openid-configuration" => (200, disc(base)),
            "/token" => (200, r#"{"access_token":"at2","refresh_token":"rt2","expires_in":300}"#.into()),
            "/revoke" => (200, "{}".into()),
            _ => (404, "{}".into()),
        }));
        let s = OidcSettings { client_id: "koval-panel".into(), client_secret: Some("s3cret".into()), ..settings(&m) };
        assert!(!format!("{s:?}").contains("s3cret"));
        let http = http_client().unwrap();
        let old = StoredSession { issuer: s.issuer.clone(), client_id: s.client_id.clone(), refresh_token: "rt1".into(), access_token: None, access_expires_at: 0 };
        assert_eq!(fresh_access_token(&old), None);
        let new = refresh_session(&http, &s, &old).unwrap();
        assert_eq!((new.refresh_token.as_str(), fresh_access_token(&new)), ("rt2", Some("at2")));
        revoke_session(&http, &s, &new).unwrap();
        for (path, refresh) in [("/token", ("refresh_token", "rt1")), ("/revoke", ("token", "rt2"))] {
            let b = &m.hits(path)[0];
            assert_eq!(form(b, "client_secret").as_deref(), Some("s3cret"), "{path}");
            assert_eq!(form(b, "client_id").as_deref(), Some("koval-panel"), "{path}");
            assert_eq!(form(b, refresh.0).as_deref(), Some(refresh.1), "{path}");
        }
    }
}
