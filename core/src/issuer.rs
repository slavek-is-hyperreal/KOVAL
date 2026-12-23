//! Where the OIDC issuer comes from, and whether to trust it.
//!
//! Precedence: `KOVAL_OIDC_ISSUER`, then a value set by the user
//! (`koval config set-issuer`), then the server's `GET /auth/config`
//! (cached in the config file as `discovered`). Every source is checked with
//! the same rule as the server: https, or http on loopback only.

use crate::config::Config;
use crate::error::{ErrorCode, KovalError};
use crate::lang::Text;
use crate::text;
use schema::AuthConfigResponse;

pub const SOURCE_MANUAL: &str = "manual";
pub const SOURCE_DISCOVERED: &str = "discovered";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssuerSource {
    Env,
    Config,
    Discovered,
}

impl IssuerSource {
    pub fn label(self) -> &'static str {
        match self {
            IssuerSource::Env => "KOVAL_OIDC_ISSUER",
            IssuerSource::Config => "config file",
            IssuerSource::Discovered => "server /auth/config",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedIssuer {
    pub issuer: String,
    pub source: IssuerSource,
    /// The config file should be updated to this issuer (as `discovered`).
    pub cache: bool,
}

/// Trims and checks an issuer URL (trailing slashes removed).
pub fn validate_issuer(raw: &str, from: &str) -> Result<String, KovalError> {
    let v = raw.trim().trim_end_matches('/').to_string();
    if schema::issuer_url_is_acceptable(&v) {
        Ok(v)
    } else {
        let from_pl = match from {
            "the command line" => "wiersz poleceń",
            "the config file" => "plik ustawień",
            "the server (/auth/config)" => "serwer (/auth/config)",
            other => other,
        };
        Err(KovalError::new(
            ErrorCode::IssuerInvalid,
            Text::both(
                format!("OIDC issuer from {from} is not acceptable: '{v}' (must be https, or http on loopback)"),
                format!("adres serwera logowania „{v}” jest niedopuszczalny (źródło: {from_pl}); musi być https albo http na tym samym komputerze"),
            ),
        ))
    }
}

/// `GET <server>/auth/config` (no authentication).
pub fn fetch_auth_config(server_url: &str) -> Result<AuthConfigResponse, KovalError> {
    let http = crate::oidc::http_client()?;
    let url = format!("{}/auth/config", server_url.trim_end_matches('/'));
    let resp = http
        .get(&url)
        .send()
        .map_err(|e| KovalError::new(ErrorCode::Network, text!("cannot fetch {url}: {e}", "nie udało się pobrać {url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(KovalError::from_http(resp.status().as_u16(), "", None));
    }
    resp.json::<AuthConfigResponse>()
        .map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("bad /auth/config document: {e}", "zły dokument /auth/config: {e}")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Trust a cached value without network access (every ordinary command).
    Cached,
    /// Ask the server again and compare with the cache (`koval login`).
    Verify,
}

/// Decides the issuer. `discover` returns the server's issuer (`None` when the
/// server runs in legacy mode); it is called only when needed.
///
/// `Ok(None)` means "no issuer known and none announced".
pub fn resolve(
    env: Option<&str>,
    cfg: &Config,
    use_: Use,
    accept_new: bool,
    discover: &mut dyn FnMut() -> Result<Option<String>, KovalError>,
) -> Result<Option<ResolvedIssuer>, KovalError> {
    if let Some(e) = env.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(ResolvedIssuer { issuer: validate_issuer(e, "KOVAL_OIDC_ISSUER")?, source: IssuerSource::Env, cache: false }));
    }
    let cached = cfg.oidc_issuer.as_deref().filter(|s| !s.trim().is_empty());
    let manual = cfg.oidc_issuer_source.as_deref() == Some(SOURCE_MANUAL);
    if let Some(c) = cached {
        if manual || use_ == Use::Cached {
            return Ok(Some(ResolvedIssuer { issuer: validate_issuer(c, "the config file")?, source: IssuerSource::Config, cache: false }));
        }
    }
    let Some(found) = discover()? else { return Ok(None) };
    let found = validate_issuer(&found, "the server (/auth/config)")?;
    if let Some(c) = cached {
        let c = c.trim().trim_end_matches('/');
        if c != found && !accept_new {
            return Err(KovalError::new(
                ErrorCode::IssuerChanged,
                text!("the server now announces issuer '{found}', but '{c}' is cached in the config file", "serwer podaje teraz serwer logowania „{found}”, a w ustawieniach zapamiętano „{c}”"),
            )
            .with_hint(text!("Possible server compromise or misconfiguration. If the change is expected, run: koval login --accept-new-issuer", "To może być włamanie na serwer albo błąd w jego ustawieniach. Jeśli zmiana była planowana, uruchom: koval login --accept-new-issuer")));
        }
    }
    let cache = cached.map(|c| c.trim_end_matches('/') != found).unwrap_or(true);
    Ok(Some(ResolvedIssuer { issuer: found, source: IssuerSource::Discovered, cache }))
}

impl Config {
    /// Records a discovered issuer (never overwrites a manual one).
    pub fn cache_discovered_issuer(&mut self, issuer: &str) {
        if self.oidc_issuer_source.as_deref() == Some(SOURCE_MANUAL) {
            return;
        }
        self.oidc_issuer = Some(issuer.to_string());
        self.oidc_issuer_source = Some(SOURCE_DISCOVERED.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(issuer: Option<&str>, source: Option<&str>) -> Config {
        Config { oidc_issuer: issuer.map(Into::into), oidc_issuer_source: source.map(Into::into), ..Default::default() }
    }
    fn found(s: &'static str) -> impl FnMut() -> Result<Option<String>, KovalError> {
        move || Ok(Some(s.to_string()))
    }
    fn never() -> impl FnMut() -> Result<Option<String>, KovalError> {
        || panic!("discovery must not run")
    }

    #[test]
    fn validation_accepts_https_and_loopback_http_only() {
        assert_eq!(validate_issuer(" https://idp.example/realms/k/ ", "t").unwrap(), "https://idp.example/realms/k");
        assert!(validate_issuer("http://127.0.0.1:8180/realms/k", "t").is_ok());
        assert!(validate_issuer("http://localhost:8180/realms/k", "t").is_ok());
        for bad in ["http://idp.example/realms/k", "http://127.0.0.1.evil.example/r", "file:///x", "", "javascript:1"] {
            assert_eq!(validate_issuer(bad, "t").unwrap_err().code, ErrorCode::IssuerInvalid, "{bad}");
        }
    }

    #[test]
    fn env_wins_over_config_and_discovery() {
        let c = cfg(Some("https://cfg.example/r"), Some(SOURCE_MANUAL));
        let r = resolve(Some("https://env.example/r"), &c, Use::Verify, false, &mut never()).unwrap().unwrap();
        assert_eq!((r.issuer.as_str(), r.source), ("https://env.example/r", IssuerSource::Env));
        // an unacceptable env value is an error, not a fall-through
        assert_eq!(resolve(Some("http://evil.example/r"), &c, Use::Cached, false, &mut never()).unwrap_err().code, ErrorCode::IssuerInvalid);
    }

    #[test]
    fn manual_config_wins_over_discovery_even_when_verifying() {
        let c = cfg(Some("https://cfg.example/r"), Some(SOURCE_MANUAL));
        let r = resolve(None, &c, Use::Verify, false, &mut never()).unwrap().unwrap();
        assert_eq!((r.issuer.as_str(), r.source, r.cache), ("https://cfg.example/r", IssuerSource::Config, false));
    }

    #[test]
    fn discovered_cache_is_used_without_network_for_ordinary_commands() {
        let c = cfg(Some("https://d.example/r"), Some(SOURCE_DISCOVERED));
        let r = resolve(None, &c, Use::Cached, false, &mut never()).unwrap().unwrap();
        assert_eq!(r.issuer, "https://d.example/r");
    }

    #[test]
    fn discovery_fills_an_empty_cache_and_legacy_server_yields_none() {
        let r = resolve(None, &cfg(None, None), Use::Cached, false, &mut found("https://s.example/r/")).unwrap().unwrap();
        assert_eq!((r.issuer.as_str(), r.source, r.cache), ("https://s.example/r", IssuerSource::Discovered, true));
        assert!(resolve(None, &cfg(None, None), Use::Cached, false, &mut || Ok(None)).unwrap().is_none());
    }

    #[test]
    fn discovered_issuer_must_be_acceptable() {
        let e = resolve(None, &cfg(None, None), Use::Verify, false, &mut found("http://idp.example/r")).unwrap_err();
        assert_eq!(e.code, ErrorCode::IssuerInvalid);
    }

    #[test]
    fn changed_issuer_is_refused_unless_accepted() {
        let c = cfg(Some("https://old.example/r"), Some(SOURCE_DISCOVERED));
        let e = resolve(None, &c, Use::Verify, false, &mut found("https://new.example/r")).unwrap_err();
        assert_eq!(e.code, ErrorCode::IssuerChanged);
        assert!(e.effective_hint().contains("--accept-new-issuer"));
        let r = resolve(None, &c, Use::Verify, true, &mut found("https://new.example/r")).unwrap().unwrap();
        assert_eq!((r.issuer.as_str(), r.cache), ("https://new.example/r", true));
        // same issuer: fine, nothing to rewrite
        let r = resolve(None, &c, Use::Verify, false, &mut found("https://old.example/r/")).unwrap().unwrap();
        assert!(!r.cache);
    }

    #[test]
    fn caching_never_overwrites_a_manual_value() {
        let mut c = cfg(Some("https://m.example/r"), Some(SOURCE_MANUAL));
        c.cache_discovered_issuer("https://x.example/r");
        assert_eq!(c.oidc_issuer.as_deref(), Some("https://m.example/r"));
        let mut c = cfg(None, None);
        c.cache_discovered_issuer("https://x.example/r");
        assert_eq!((c.oidc_issuer.as_deref(), c.oidc_issuer_source.as_deref()), (Some("https://x.example/r"), Some(SOURCE_DISCOVERED)));
    }
}
