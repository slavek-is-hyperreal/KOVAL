use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::error::{ErrorCode, KovalError};
use crate::lang::{self, Text};
use crate::text;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Config {
    pub server_url: Option<String>,
    /// OIDC issuer (realm URL): set by `config set-issuer` or cached from the
    /// server's `/auth/config`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer: Option<String>,
    /// `manual` (set by the user, never replaced by discovery) or `discovered`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer_source: Option<String>,
    /// The CLI's client id at the identity provider when it is not
    /// `koval-cli`: cached from the server's `/auth/config` at login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_client_id: Option<String>,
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

    /// Load the config file. Only a missing file yields defaults: one that
    /// cannot be read, or is not the JSON of a configuration, is an error.
    pub fn load() -> Result<Self, KovalError> {
        Self::load_from(&Self::file_path())
    }

    pub fn load_from(path: &std::path::Path) -> Result<Self, KovalError> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => {
                return Err(KovalError::new(ErrorCode::LocalIo, text!("cannot read the configuration file {path}: {io}", path = path.display(), io = lang::io(&e))));
            }
        };
        // The parser's own message may quote a value, which may be a secret
        // that an earlier version kept here.
        serde_json::from_slice(&bytes).map_err(|e| {
            KovalError::new(ErrorCode::LocalIo, text!("the configuration file {path} is not valid (line {line}, column {column}); it was left as it is", path = path.display(), line = e.line(), column = e.column()))
                .with_hint(text!("Repair the JSON in {path}, or move the file away and set the values again: koval config set-server <url>, then koval login.", path = path.display()))
        })
    }

    /// `$KOVAL_OIDC_CLI_CLIENT`, else the cached one, else `koval-cli`.
    pub fn cli_client_id(&self) -> String {
        std::env::var("KOVAL_OIDC_CLI_CLIENT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.oidc_client_id.clone())
            .unwrap_or_else(|| crate::oidc::CLI_CLIENT_ID.to_string())
    }

    pub fn save(&self) -> Result<(), KovalError> {
        self.save_to(&Self::file_path())
    }

    /// Replaces the file as a whole: the new content is written beside it, in
    /// a file that only the owner can read from the start, and then renamed
    /// over it. A file that [`Config::load_from`] refuses is not replaced.
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), KovalError> {
        let io = |what: Text| KovalError::new(ErrorCode::LocalIo, what);
        let failed = |e: std::io::Error| io(text!("failed to write config file: {io}", io = lang::io(&e)));
        Self::load_from(path)?;
        // Through a link, the file it points to is the one replaced.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(text!("failed to create config directory: {io}", io = lang::io(&e))))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("failed to serialize config: {e}", e)))?;
        let mut tmp = path.clone().into_os_string();
        tmp.push(format!(".{}.tmp", std::process::id()));
        let tmp = PathBuf::from(tmp);
        let _ = std::fs::remove_file(&tmp);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // The file of one person: owner-only.
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(failed)?;
        use std::io::Write;
        let written = file.write_all(json.as_bytes()).and_then(|()| file.sync_all()).and_then(|()| std::fs::rename(&tmp, &path));
        written.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            failed(e)
        })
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
        let dir = std::env::temp_dir().join(format!("koval-client-cfg-{}", std::process::id()));
        let path = dir.join("config.json");
        let cfg = Config { server_url: Some("http://x".into()), ..Default::default() };
        cfg.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back.server_url.as_deref(), Some("http://x"));
        
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_file_with_an_old_api_token_loads_and_drops_it_when_saved() {
        let dir = std::env::temp_dir().join(format!("koval-client-cfg-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"server_url":"http://x","token":"koval_old"}"#).unwrap();
        let cfg = Config::load_from(&path).unwrap();
        assert_eq!(cfg.server_url.as_deref(), Some("http://x"));
        cfg.save_to(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("koval_old"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load_from(std::path::Path::new("/nonexistent/koval/config.json")).unwrap();
        assert!(c.server_url.is_none());
    }

    #[cfg(unix)]
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("koval-client-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[cfg(unix)]
    fn set_mode(path: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(unix)]
    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn saving_replaces_the_file_and_narrows_its_mode() {
        use std::io::Read;
        let dir = scratch("wide");
        let path = dir.join("config.json");
        std::fs::write(&path, "{}").unwrap();
        set_mode(&path, 0o644);
        let mut before = std::fs::File::open(&path).unwrap();
        Config { server_url: Some("secret".into()), ..Default::default() }.save_to(&path).unwrap();
        let mut seen = String::new();
        before.read_to_string(&mut seen).unwrap();
        assert_eq!(seen, "{}", "the old file was written in place");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(names(&dir), ["config.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_config_file_stays_linked() {
        let dir = scratch("link");
        let (file, link) = (dir.join("real.json"), dir.join("config.json"));
        std::fs::write(&file, "{}").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        Config { server_url: Some("t".into()), ..Default::default() }.save_to(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"t\""));
        assert_eq!(mode(&file), 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_name_ending_in_tmp_is_saved() {
        let dir = scratch("tmpname");
        let path = dir.join("koval.tmp");
        std::fs::write(&path, "{}").unwrap();
        Config { server_url: Some("t".into()), ..Default::default() }.save_to(&path).unwrap();
        assert_eq!(names(&dir), ["koval.tmp"]);
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"t\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_unwritable_directory_is_an_error() {
        let dir = scratch("ro");
        let path = dir.join("config.json");
        std::fs::write(&path, "{}").unwrap();
        set_mode(&dir, 0o555);
        // Root writes there all the same; /proc/self refuses root too.
        let probe = dir.join("probe");
        let path = if std::fs::write(&probe, "").is_ok() {
            std::fs::remove_file(&probe).unwrap();
            PathBuf::from("/proc/self/koval-config.json")
        } else {
            path
        };
        let saved = Config { server_url: Some("t".into()), ..Default::default() }.save_to(&path);
        set_mode(&dir, 0o755);
        assert_eq!(saved.map_err(|e| e.code), Err(ErrorCode::LocalIo));
        assert_eq!(std::fs::read_to_string(dir.join("config.json")).unwrap(), "{}");
        assert_eq!(names(&dir), ["config.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_damaged_file_is_not_saved_over() {
        let dir = scratch("damaged");
        let path = dir.join("config.json");
        std::fs::write(&path, "{\"token\":\"SECRET\"").unwrap();
        let saved = Config::default().save_to(&path);
        assert_eq!(saved.map_err(|e| e.code), Err(ErrorCode::LocalIo));
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"token\":\"SECRET\"");
        assert_eq!(names(&dir), ["config.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
