//! Token acquisition behind one small trait.
//!
//! Environment variable, config file, stored OIDC session (device flow) and
//! OIDC service account (client credentials). The API client only sees
//! `TokenSource`.

use crate::error::{ErrorCode, KovalError};
use crate::text;
use crate::oidc::{self, OidcSettings};
use std::path::PathBuf;
use std::sync::Mutex;

pub trait TokenSource {
    /// Human-readable source name (for diagnostics, never contains the secret).
    fn name(&self) -> &'static str;
    /// Return a bearer token, or `KV-A0001` when this source has none.
    fn token(&self) -> Result<String, KovalError>;
}

fn no_token(source: &str) -> KovalError {
    KovalError::new(ErrorCode::NoToken, text!("no bearer token from {source}", "brak tokenu; źródło: {source}"))
}

/// Reads the token from an environment variable (default `KOVAL_TOKEN`).
pub struct EnvToken {
    var: String,
}

impl EnvToken {
    pub fn new() -> Self {
        Self::with_var("KOVAL_TOKEN")
    }
    pub fn with_var(var: &str) -> Self {
        EnvToken { var: var.to_string() }
    }
}

impl Default for EnvToken {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenSource for EnvToken {
    fn name(&self) -> &'static str {
        "environment"
    }
    fn token(&self) -> Result<String, KovalError> {
        match std::env::var(&self.var) {
            Ok(t) if !t.trim().is_empty() => Ok(t.trim().to_string()),
            _ => Err(no_token(&format!("${}", self.var))),
        }
    }
}

/// Token stored in the config file.
pub struct ConfigToken(pub Option<String>);

impl TokenSource for ConfigToken {
    fn name(&self) -> &'static str {
        "config file"
    }
    fn token(&self) -> Result<String, KovalError> {
        match &self.0 {
            Some(t) if !t.trim().is_empty() => Ok(t.trim().to_string()),
            _ => Err(no_token("the config file")),
        }
    }
}

/// Stored OIDC session (from `koval login`): returns the cached access token
/// or refreshes it. It never starts a login; without a session it reports
/// `KV-A0001` so the chain falls through to the next source.
pub struct DeviceFlow {
    settings: Option<OidcSettings>,
    session: PathBuf,
}

impl DeviceFlow {
    /// Configured by `KOVAL_OIDC_ISSUER`; the session file by `KOVAL_OIDC_SESSION`.
    pub fn from_env() -> Self {
        DeviceFlow { settings: OidcSettings::from_env(), session: oidc::session_path() }
    }
    pub fn new(settings: Option<OidcSettings>, session: PathBuf) -> Self {
        DeviceFlow { settings, session }
    }
}

impl TokenSource for DeviceFlow {
    fn name(&self) -> &'static str {
        "oidc device flow"
    }
    fn token(&self) -> Result<String, KovalError> {
        let Some(s) = &self.settings else { return Err(no_token("OIDC (KOVAL_OIDC_ISSUER is not set)")) };
        let http = oidc::http_client()?;
        match oidc::access_token_from_session(&http, s, &self.session)? {
            Some(t) => Ok(t),
            None => Err(no_token("an OIDC session (run: koval login)")),
        }
    }
}

/// OAuth2 client credentials for service accounts (CI, agents). The secret is
/// read from the file named by `KOVAL_OIDC_CLIENT_SECRET_FILE`, never from an
/// environment value.
pub struct ServiceAccount {
    issuer: Option<String>,
    client_id: Option<String>,
    secret_file: Option<String>,
    cache: Mutex<Option<oidc::CachedAccess>>,
}

impl ServiceAccount {
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Self::new(OidcSettings::from_env().map(|s| s.issuer), get("KOVAL_OIDC_CLIENT_ID"), get("KOVAL_OIDC_CLIENT_SECRET_FILE"))
    }
    /// Client id and secret file from the environment, issuer given (resolved
    /// from env, config or server discovery by the caller).
    pub fn from_env_with_issuer(issuer: Option<String>) -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Self::new(issuer, get("KOVAL_OIDC_CLIENT_ID"), get("KOVAL_OIDC_CLIENT_SECRET_FILE"))
    }
    pub fn new(issuer: Option<String>, client_id: Option<String>, secret_file: Option<String>) -> Self {
        ServiceAccount { issuer, client_id, secret_file, cache: Mutex::new(None) }
    }
    /// True when a client id is configured (the source is meant to be used).
    pub fn is_configured(&self) -> bool {
        self.client_id.is_some()
    }
}

impl TokenSource for ServiceAccount {
    fn name(&self) -> &'static str {
        "service account"
    }
    fn token(&self) -> Result<String, KovalError> {
        let Some(client_id) = &self.client_id else { return Err(no_token("a service account (KOVAL_OIDC_CLIENT_ID is not set)")) };
        let (Some(issuer), Some(file)) = (&self.issuer, &self.secret_file) else {
            return Err(KovalError::new(ErrorCode::TokenSourceUnavailable, text!("service account needs KOVAL_OIDC_ISSUER and KOVAL_OIDC_CLIENT_SECRET_FILE", "konto usługi wymaga KOVAL_OIDC_ISSUER i KOVAL_OIDC_CLIENT_SECRET_FILE")));
        };
        if let Some(c) = self.cache.lock().unwrap().as_ref() {
            if oidc::cached_is_fresh(c) {
                return Ok(c.token.clone());
            }
        }
        let secret = oidc::read_secret_file(file)?;
        let http = oidc::http_client()?;
        let c = oidc::client_credentials(&http, issuer, client_id, &secret)?;
        let t = c.token.clone();
        *self.cache.lock().unwrap() = Some(c);
        Ok(t)
    }
}

/// Tries sources in order; the first that yields a token wins. A source that
/// is merely absent (`KV-A0001`) falls through; other errors are returned.
pub struct ChainTokenSource(pub Vec<Box<dyn TokenSource>>);

impl TokenSource for ChainTokenSource {
    fn name(&self) -> &'static str {
        "chain"
    }
    fn token(&self) -> Result<String, KovalError> {
        for s in &self.0 {
            match s.token() {
                Ok(t) => return Ok(t),
                Err(e) if e.code == ErrorCode::NoToken => continue,
                Err(e) => return Err(e),
            }
        }
        Err(KovalError::new(ErrorCode::NoToken, text!("no bearer token found", "brak logowania i brak tokenu")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_token_present_and_absent() {
        assert_eq!(ConfigToken(Some(" abc ".into())).token().unwrap(), "abc");
        assert_eq!(ConfigToken(None).token().unwrap_err().code, ErrorCode::NoToken);
        assert_eq!(ConfigToken(Some("  ".into())).token().unwrap_err().code, ErrorCode::NoToken);
    }

    #[test]
    fn env_token_reads_named_variable() {
        // Unique variable names: tests run in parallel and the environment is global.
        std::env::set_var("KOVAL_TEST_TOKEN_SET", "tok");
        assert_eq!(EnvToken::with_var("KOVAL_TEST_TOKEN_SET").token().unwrap(), "tok");
        assert_eq!(EnvToken::with_var("KOVAL_TEST_TOKEN_UNSET").token().unwrap_err().code, ErrorCode::NoToken);
    }

    #[test]
    fn chain_falls_through_absent_sources() {
        let chain = ChainTokenSource(vec![Box::new(EnvToken::with_var("KOVAL_TEST_TOKEN_UNSET2")), Box::new(ConfigToken(Some("cfg".into())))]);
        assert_eq!(chain.token().unwrap(), "cfg");
    }

    #[test]
    fn unconfigured_oidc_sources_fall_through() {
        let chain = ChainTokenSource(vec![
            Box::new(ServiceAccount::new(None, None, None)),
            Box::new(DeviceFlow::new(None, PathBuf::from("/nonexistent/session.json"))),
            Box::new(ConfigToken(Some("cfg".into()))),
        ]);
        assert_eq!(chain.token().unwrap(), "cfg");
        assert_eq!(ServiceAccount::new(None, None, None).token().unwrap_err().code, ErrorCode::NoToken);
    }

    #[test]
    fn half_configured_service_account_is_a_real_error() {
        let sa = ServiceAccount::new(None, Some("ci".into()), None);
        assert_eq!(sa.token().unwrap_err().code, ErrorCode::TokenSourceUnavailable);
        let chain = ChainTokenSource(vec![Box::new(sa), Box::new(ConfigToken(Some("cfg".into())))]);
        assert_eq!(chain.token().unwrap_err().code, ErrorCode::TokenSourceUnavailable);
    }
}
