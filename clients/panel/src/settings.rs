//! What `koval-panel` reads at its start, and `koval-panel --check-config`:
//! would it start with these settings? The start itself reads them here too,
//! so the two cannot differ.

use crate::api::{Koval, Oxiterm};
use crate::panel::Config;
use std::net::SocketAddr;

pub struct Settings {
    /// The secret shared with OxiTerm.
    pub token: String,
    pub config: Config,
    pub koval: Koval,
    pub oxiterm: Oxiterm,
    pub listen: String,
    /// `None`: the panel works without acts of other programs and phone codes.
    pub key: Option<std::sync::Arc<koval_client::panel_key::PanelKey>>,
}

/// Takes `get` instead of `std::env`, so that tests do not race on it.
pub fn read(get: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
    let env = |k: &str, default: &str| get(k).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string());
    let secret = |k: &str| match env(k, "").as_str() {
        "" => Ok(None),
        f => secret_file(f).map(Some).map_err(|why| format!("{k}: {f}: {why}")),
    };
    // A file, so that a service manager can hand it over without the environment.
    let token = match secret("OXITERM_APP_TOKEN_FILE")? {
        Some(_) if get("OXITERM_APP_TOKEN").is_some_and(|v| !v.is_empty()) => return Err("set OXITERM_APP_TOKEN or OXITERM_APP_TOKEN_FILE, not both".into()),
        Some(t) => t,
        None => env("OXITERM_APP_TOKEN", ""),
    };
    if token.len() < 16 {
        return Err("set OXITERM_APP_TOKEN, or OXITERM_APP_TOKEN_FILE to a file with it: the shared secret of OxiTerm (at least 16 characters)".into());
    }
    let config = Config::new(&env("KOVAL_PANEL_CLIENT_ID", "koval-panel"), secret("KOVAL_PANEL_CLIENT_SECRET_FILE")?, &env("KOVAL_OIDC_ISSUER", ""))?;
    let address = |k: &str, default: &str| {
        let given = env(k, default);
        match reqwest::Url::parse(&given) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.has_host() => Ok(given),
            _ => Err(format!("{k} is not http(s)://host[:port]: {given}")),
        }
    };
    let koval = Koval::new(&address("KOVAL_URL", "http://127.0.0.1:8090")?).map_err(|e| format!("KOVAL_URL: {e}"))?;
    let oxiterm = Oxiterm::new(&address("OXITERM_URL", "http://127.0.0.1:8081")?, &token).map_err(|e| format!("OXITERM_URL: {e}"))?;
    let listen = env("KOVAL_PANEL_LISTEN", "127.0.0.1:8092");
    // A name such as localhost:8092 is looked up at the start.
    if listen.parse::<SocketAddr>().is_err() && !listen.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok()) {
        return Err(format!("KOVAL_PANEL_LISTEN is not address:port: {listen}"));
    }
    let key = koval_client::panel_key::PanelKey::from_lookup(get).map_err(|e| format!("the panel's key: {e}"))?.map(std::sync::Arc::new);
    Ok(Settings { token, config, koval, oxiterm, listen, key })
}

/// The first line of the file.
fn secret_file(path: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    match text.lines().next().unwrap_or("").trim() {
        "" => Err("the file is empty".into()),
        s => Ok(s.to_string()),
    }
}

/// `koval-panel --check-config`: no port is opened and nobody is asked.
/// deploy/setup-lib/root.sh knows by the first sentence that a program can do this.
pub fn check() -> Result<(), String> {
    read(&|k| std::env::var(k).ok())?;
    println!("The settings of the panel are good.\nUstawienia panelu są dobre.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(settings: &[(&str, &str)]) -> Result<Settings, String> {
        read(&|k| settings.iter().find(|s| s.0 == k).map(|s| s.1.to_string()))
    }

    #[test]
    fn the_settings_a_panel_starts_with() {
        let dir = std::env::temp_dir().join(format!("koval_panel_settings_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text).unwrap();
            dir.join(name).display().to_string()
        };
        let (token, short, empty, secret) = (file("t", "0123456789abcdef\n"), file("s", "short\n"), file("e", "\n"), file("c", "the-secret\n"));
        let gone = dir.join("none").display().to_string();
        const ISSUER: (&str, &str) = ("KOVAL_OIDC_ISSUER", "https://id.example.org/realms/koval");

        let s = of(&[("OXITERM_APP_TOKEN_FILE", &token), ("KOVAL_PANEL_CLIENT_SECRET_FILE", &secret), ISSUER]).unwrap();
        assert_eq!((s.token.as_str(), s.config.client_secret.as_deref(), s.config.client_id.as_str(), s.listen.as_str()), ("0123456789abcdef", Some("the-secret"), "koval-panel", "127.0.0.1:8092"));
        assert!(of(&[("OXITERM_APP_TOKEN", "0123456789abcdef"), ("KOVAL_PANEL_LISTEN", "localhost:8092")]).is_ok(), "as before");

        for (settings, names) in [
            (&[][..], "OXITERM_APP_TOKEN"),
            (&[("OXITERM_APP_TOKEN_FILE", short.as_str())], "at least 16"),
            (&[("OXITERM_APP_TOKEN_FILE", gone.as_str())], "OXITERM_APP_TOKEN_FILE"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("OXITERM_APP_TOKEN", "0123456789abcdef")], "not both"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("KOVAL_PANEL_CLIENT_SECRET_FILE", secret.as_str())], "KOVAL_OIDC_ISSUER"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("KOVAL_PANEL_CLIENT_SECRET_FILE", empty.as_str()), ISSUER], "KOVAL_PANEL_CLIENT_SECRET_FILE"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("KOVAL_OIDC_ISSUER", "http://id.example.org")], "KOVAL_OIDC_ISSUER"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("KOVAL_URL", "not an address")], "KOVAL_URL"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("OXITERM_URL", "not an address")], "OXITERM_URL"),
            (&[("OXITERM_APP_TOKEN_FILE", token.as_str()), ("KOVAL_PANEL_LISTEN", "8092")], "KOVAL_PANEL_LISTEN"),
        ] {
            let why = of(settings).err().unwrap_or_else(|| panic!("taken: {settings:?}"));
            assert!(why.contains(names), "{settings:?}: {why}");
            assert!(!why.contains("the-secret") && !why.contains("0123456789abcdef"), "{why}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
