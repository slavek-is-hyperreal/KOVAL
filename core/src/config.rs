use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::error::{ErrorCode, KovalError};
use crate::lang::{io_pl, Text};
use crate::text;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Config {
    pub server_url: Option<String>,
    pub token: Option<String>,
    /// OIDC issuer (realm URL): set by `config set-issuer` or cached from the
    /// server's `/auth/config`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer: Option<String>,
    /// `manual` (set by the user, never replaced by discovery) or `discovered`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer_source: Option<String>,
}

impl Config {
    /// Config file path: `$KOVAL_CONFIG`, else `~/.config/koval/config.json`.
    pub fn file_path() -> PathBuf {
        if let Ok(p) = std::env::var("KOVAL_CONFIG") {
            if !p.is_empty() {
                return PathBuf::from(p);
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".config").join("koval").join("config.json")
    }

    /// Load the config file; a missing or unreadable file yields defaults.
    pub fn load() -> Self {
        Self::load_from(&Self::file_path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), KovalError> {
        self.save_to(&Self::file_path())
    }

    pub fn save_to(&self, path: &std::path::Path) -> Result<(), KovalError> {
        let io = |en: &str, pl: &str, e: std::io::Error| KovalError::new(ErrorCode::LocalIo, Text::both(format!("{en}: {e}"), format!("{pl}: {}", io_pl(&e))));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io("failed to create config directory", "nie udało się utworzyć katalogu ustawień", e))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("failed to serialize config: {e}", "nie udało się przygotować ustawień do zapisu: {e}")))?;
        std::fs::write(path, json).map_err(|e| io("failed to write config file", "nie udało się zapisać ustawień", e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The file may hold a bearer token: owner-only.
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    /// Server URL: `$KOVAL_SERVER` wins over the config file.
    pub fn effective_server_url(&self) -> Option<String> {
        std::env::var("KOVAL_SERVER").ok().filter(|s| !s.is_empty()).or_else(|| self.server_url.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("koval-core-cfg-{}", std::process::id()));
        let path = dir.join("config.json");
        let cfg = Config { server_url: Some("http://x".into()), token: Some("t".into()), ..Default::default() };
        cfg.save_to(&path).unwrap();
        let back = Config::load_from(&path);
        assert_eq!(back.server_url.as_deref(), Some("http://x"));
        assert_eq!(back.token.as_deref(), Some("t"));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load_from(std::path::Path::new("/nonexistent/koval/config.json"));
        assert!(c.server_url.is_none() && c.token.is_none());
    }
}
