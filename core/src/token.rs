//! Token acquisition behind one small trait.
//!
//! Today: environment variable and config file. Keycloak (OIDC) sources are
//! stubbed and will be filled in later; the API client only sees `TokenSource`.

use crate::error::{ErrorCode, KovalError};

pub trait TokenSource {
    /// Human-readable source name (for diagnostics, never contains the secret).
    fn name(&self) -> &'static str;
    /// Return a bearer token, or `KV-A0001` when this source has none.
    fn token(&self) -> Result<String, KovalError>;
}

fn no_token(source: &str) -> KovalError {
    KovalError::new(ErrorCode::NoToken, format!("no bearer token from {source}"))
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

/// OIDC Device Authorization Grant (RFC 8628) against Keycloak.
/// TODO(keycloak): request device code, poll the token endpoint, cache and
/// refresh tokens. Never prompts by itself; the front end shows the user code.
pub struct DeviceFlow;

impl TokenSource for DeviceFlow {
    fn name(&self) -> &'static str {
        "oidc device flow"
    }
    fn token(&self) -> Result<String, KovalError> {
        Err(KovalError::new(ErrorCode::TokenSourceUnavailable, "OIDC device flow is not implemented yet"))
    }
}

/// OAuth2 client-credentials for service accounts (CI, agents).
/// TODO(keycloak): exchange client id and secret at the token endpoint.
pub struct ServiceAccount;

impl TokenSource for ServiceAccount {
    fn name(&self) -> &'static str {
        "service account"
    }
    fn token(&self) -> Result<String, KovalError> {
        Err(KovalError::new(ErrorCode::TokenSourceUnavailable, "service-account (client credentials) is not implemented yet"))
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
        Err(KovalError::new(ErrorCode::NoToken, "no bearer token found"))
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
    fn chain_stops_on_real_errors_and_stubs_are_unavailable() {
        let chain = ChainTokenSource(vec![Box::new(DeviceFlow), Box::new(ConfigToken(Some("cfg".into())))]);
        assert_eq!(chain.token().unwrap_err().code, ErrorCode::TokenSourceUnavailable);
        assert_eq!(ServiceAccount.token().unwrap_err().code, ErrorCode::TokenSourceUnavailable);
    }
}
