//! The key of KOVAL's panel (`docs/api.md`): it tells the server that a
//! request comes from the panel, and opens nothing by itself. For each session
//! the panel makes a [`Session`] too, whose key signs once the person's phone
//! code has opened the administrator's part for it.

use crate::client::Signer;
use crate::error::{ErrorCode, KovalError};
use crate::text;
use base64::{engine::general_purpose::STANDARD, engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use koval_provenance::proof::{FactorKey, Level, Request, SEED_LEN};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::Zeroizing;

/// The first word of the file with the secret, and of the one with the public part.
const SECRET: &str = "koval-panel-key-v1";
const PUBLIC: &str = "koval-panel-key-v1.pub";
const MAX_FILE: u64 = 512;
/// The name of the systemd credential.
const CREDENTIAL: &str = "panel-key";

pub struct PanelKey(FactorKey);

fn failed(path: &Path, e: &std::io::Error) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, text!("{path}: {why}", path = path.display(), why = koval_lang::io(e)))
}

impl PanelKey {
    /// Writes a new secret to `path`, for its owner alone, and the public part
    /// beside it, with `.pub` behind the name. Never over a file that is there.
    /// Gives the id of the key and the name of the second file.
    pub fn make(path: &Path) -> Result<(String, PathBuf), KovalError> {
        let key = FactorKey::generate().map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))?;
        let mut name = path.as_os_str().to_owned();
        name.push(".pub");
        let public = PathBuf::from(name);
        // The public part first: a secret without it would be in the way of the next try.
        write_new(&public, format!("{PUBLIC} {}\n", STANDARD.encode(key.public_key())).as_bytes(), 0o644)?;
        let secret = Zeroizing::new(format!("{SECRET} {}\n", *Zeroizing::new(URL_SAFE_NO_PAD.encode(key.seed().as_slice()))));
        if let Err(e) = write_new(path, secret.as_bytes(), 0o600) {
            let _ = std::fs::remove_file(&public);
            return Err(e);
        }
        Ok((key.id().to_string(), public))
    }

    pub fn read(path: &Path) -> Result<PanelKey, KovalError> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            // Without waiting for the other end of a pipe.
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = options.open(path).map_err(|e| failed(path, &e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // Not the group: systemd gives a credential to the service's user
            // with an access list, and the bits of the group show its mask.
            if file.metadata().map_err(|e| failed(path, &e))?.permissions().mode() & 0o007 != 0 {
                return Err(KovalError::new(ErrorCode::LocalIo, text!("{path} can be read by everybody on this computer: set its mode to 0600 and make a new key", path = path.display())));
            }
        }
        let mut held = Zeroizing::new(String::with_capacity(MAX_FILE as usize + 1));
        file.take(MAX_FILE).read_to_string(&mut held).map_err(|e| failed(path, &e))?;
        let seed = held.trim_end().strip_prefix(SECRET).and_then(|s| s.strip_prefix(' ')).and_then(|s| URL_SAFE_NO_PAD.decode(s).ok()).map(Zeroizing::new);
        let seed: Option<[u8; SEED_LEN]> = seed.and_then(|s| s.as_slice().try_into().ok());
        let seed = Zeroizing::new(seed.ok_or_else(|| KovalError::new(ErrorCode::LocalIo, text!("{path} is not the secret of a panel's key", path = path.display())))?);
        Ok(PanelKey(FactorKey::from_seed(&seed)))
    }

    /// The key this process is to use: `KOVAL_PANEL_KEY_FILE`, else the systemd
    /// credential `panel-key`. `None`: neither is there.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Option<PanelKey>, KovalError> {
        let set = |name: &str| get(name).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
        if let Some(file) = set("KOVAL_PANEL_KEY_FILE") {
            return PanelKey::read(&file).map(Some);
        }
        match set("CREDENTIALS_DIRECTORY").map(|d| d.join(CREDENTIAL)).filter(|f| f.symlink_metadata().is_ok()) {
            Some(file) => PanelKey::read(&file).map(Some),
            None => Ok(None),
        }
    }

    pub fn id(&self) -> String {
        self.0.id().to_string()
    }

    /// For [`crate::ApiClient::signed_by`]. `server`: [`crate::client::FactorsView::server`].
    pub fn signer(self: &Arc<Self>, server: &str) -> Arc<dyn Signer> {
        Arc::new(By { key: self.clone(), server: server.into() })
    }
}

/// The key of one session of the panel, in memory only.
pub struct Session(PanelKey);

impl Session {
    pub fn new() -> Result<Arc<Session>, KovalError> {
        FactorKey::generate().map(|k| Arc::new(Session(PanelKey(k)))).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))
    }

    /// For [`crate::ApiClient::open_part_by_phone`].
    pub fn public_key(&self) -> &[u8] {
        self.0 .0.public_key()
    }

    /// As [`PanelKey::signer`], once the part is open.
    pub fn signer(self: &Arc<Self>, server: &str) -> Arc<dyn Signer> {
        Arc::new(By { key: self.clone(), server: server.into() })
    }
}

trait Holds: Send + Sync {
    fn key(&self) -> &FactorKey;
}

impl Holds for PanelKey {
    fn key(&self) -> &FactorKey {
        &self.0
    }
}

impl Holds for Session {
    fn key(&self) -> &FactorKey {
        &self.0 .0
    }
}

struct By<K> {
    key: Arc<K>,
    server: String,
}

impl<K: Holds> Signer for By<K> {
    fn sign(&self, method: &str, path: &str, body: [u8; 48], token: [u8; 48]) -> Result<Option<String>, KovalError> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0);
        self.key
            .key()
            .sign_request(&Request { method, path, body, token, server: &self.server }, Level::Full, now)
            .map(Some)
            .map_err(|_| KovalError::new(ErrorCode::LocalIo, text!("the panel's key gave no proof")))
    }
}

fn write_new(path: &Path, bytes: &[u8], mode: u32) -> Result<(), KovalError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path).map_err(|e| failed(path, &e))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|e| failed(path, &e))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn a_key_is_made_once_read_again_and_kept_from_others() {
        let dir = std::env::temp_dir().join(format!("koval-panel-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("panel-key");
        let mode = |f: &Path| std::fs::metadata(f).unwrap().permissions().mode() & 0o777;
        let (id, public) = PanelKey::make(&file).unwrap();
        assert_eq!((mode(&file), public.file_name().unwrap().to_str()), (0o600, Some("panel-key.pub")));
        assert_eq!(PanelKey::read(&file).unwrap().id(), id);
        let written = std::fs::read_to_string(&public).unwrap();
        assert_eq!(koval_provenance::proof::KeyId::of(&STANDARD.decode(written.trim().strip_prefix("koval-panel-key-v1.pub ").unwrap()).unwrap()).to_string(), id);
        // Never over a file that is there, whichever of the two.
        assert!(PanelKey::make(&file).is_err());
        std::fs::remove_file(&public).unwrap();
        assert!(PanelKey::make(&file).is_err() && !public.exists());
        assert_eq!(PanelKey::read(&file).unwrap().id(), id);

        let of = |vars: &[(&str, &str)]| PanelKey::from_lookup(&|k| vars.iter().find(|v| v.0 == k).map(|v| v.1.to_string()));
        assert!(of(&[]).unwrap().is_none() && of(&[("KOVAL_PANEL_KEY_FILE", " ")]).unwrap().is_none());
        assert_eq!(of(&[("CREDENTIALS_DIRECTORY", dir.to_str().unwrap())]).unwrap().unwrap().id(), id);
        assert!(of(&[("CREDENTIALS_DIRECTORY", "/nonexistent")]).unwrap().is_none());
        // One that is named has to be there.
        assert!(of(&[("KOVAL_PANEL_KEY_FILE", "/nonexistent"), ("CREDENTIALS_DIRECTORY", dir.to_str().unwrap())]).is_err());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o440)).unwrap();
        assert!(PanelKey::read(&file).is_ok());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o604)).unwrap();
        assert!(PanelKey::read(&file).is_err());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        for bad in ["", "koval-panel-key-v1 ", "koval-panel-key-v1 AAAA", "koval-panel-key-v1.pub AAAA"] {
            std::fs::write(&file, bad).unwrap();
            assert!(PanelKey::read(&file).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
