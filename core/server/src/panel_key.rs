//! The panel's own key (`docs/api.md`). A client's name proves nothing, so the
//! panel signs its requests with a key whose public part root has entered.
//! That gives them a protected place and no right: the administrator's part
//! still needs the person's factor.
//!
//! What is entered lies in the database and is read for each request it
//! signs, so another key, or none, counts at once.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use koval_lang::{text, Text};
use koval_provenance::proof::{KeyId, PUBLIC_KEY_LEN};
use rusqlite::{Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};

/// The first word of a file with the public part.
pub const PUBLIC: &str = "koval-panel-key-v1.pub";
/// The longest such file.
pub const MAX_FILE: usize = 8192;
/// The panel's name in the role file, whatever it is called at the provider. A
/// sign-in that was made through another program is none at the panel.
pub const CLIENT: &str = "koval-panel";
const FACT: &str = "panel_key";

/// As root's command gives it, and as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelKey {
    /// Base64.
    key: String,
}

impl PanelKey {
    /// `file`: what `koval-panel new-key` has written beside the secret.
    pub fn of_file(file: &str) -> Result<PanelKey, Text> {
        let key = file.trim_end().strip_prefix(PUBLIC).and_then(|r| r.strip_prefix(' ')).unwrap_or_default();
        PanelKey { key: key.into() }.checked()
    }

    /// The other side of the socket is not believed to have looked.
    pub fn checked(self) -> Result<PanelKey, Text> {
        if self.public_key().is_none() {
            return Err(text!("this is not the public part of a panel's key: koval-panel new-key writes it into a file that ends in .pub"));
        }
        Ok(self)
    }

    pub fn public_key(&self) -> Option<Vec<u8>> {
        STANDARD.decode(&self.key).ok().filter(|k| k.len() == PUBLIC_KEY_LEN)
    }

    pub fn id(&self) -> KeyId {
        KeyId::of(&self.public_key().unwrap_or_default())
    }

    /// What root types: short, and another one for each key.
    pub fn name(&self) -> String {
        format!("{CLIENT} {}", &koval_provenance::hex(&self.id().0)[..8])
    }

    pub fn text(&self) -> Text {
        text!("Key: {id}\n\nRequests that this key has signed count as coming from KOVAL's panel, for people signed in there. The panel can then show them the text of a dangerous act and take their phone code for it. The key alone opens nothing.", id = self.id())
    }
}

/// The key in force.
pub fn read(conn: &Connection) -> Result<Option<PanelKey>, rusqlite::Error> {
    let kept: Option<String> = conn.query_row("SELECT value FROM server_facts WHERE name = ?1", [FACT], |r| r.get(0)).optional()?;
    // What cannot be read is no key.
    Ok(kept.and_then(|k| serde_json::from_str::<PanelKey>(&k).ok()).and_then(|k| k.checked().ok()))
}

/// In the caller's transaction. `None` takes the key away.
pub fn write(tx: &Connection, key: Option<&PanelKey>) -> Result<(), rusqlite::Error> {
    match key.and_then(|k| serde_json::to_string(k).ok()) {
        Some(k) => tx.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES (?1, ?2)", [FACT, &k]),
        None => tx.execute("DELETE FROM server_facts WHERE name = ?1", [FACT]),
    }
    .map(drop)
}
