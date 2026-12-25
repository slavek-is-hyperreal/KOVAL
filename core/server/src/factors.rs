//! KOVAL's own second factor (`docs/second-factor.md`): the keys of added
//! computers, and the codes with which a person sets one up.
//!
//! A code is made in a trusted place (root on the server, or an administrator's
//! approved act) and typed where the factor is to be. It is bound to one
//! person of one provider, works once and for ten minutes. Only an HMAC of it
//! is stored: 40 bits could be found from a plain digest in a stolen database.
//! Its key lies in a file apart from the database, because root's command is
//! another process than the server.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use koval_lang::{text, Text};
use koval_provenance::proof::server_is_sound;
use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use zeroize::Zeroizing;

/// How long a code can be typed.
pub const CODE_TTL_S: i64 = 600;
/// 32 symbols, without 0, 1, I and O.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 8;
/// The number of a person at the provider, as the role file limits it.
const MAX_SUBJECT: usize = 255;
const KEY_FILE: &str = "factor.key";
const KEY_LEN: usize = 32;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS factor_codes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            issuer TEXT NOT NULL,
            subject TEXT NOT NULL,
            code_hash TEXT NOT NULL,
            made_at INTEGER NOT NULL,
            until INTEGER NOT NULL,
            made_by INTEGER REFERENCES tokens(id),
            used_at INTEGER,
            ended_at INTEGER
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_factor_codes_open ON factor_codes(issuer, subject) WHERE used_at IS NULL AND ended_at IS NULL;",
    )
}

/// The address that stands in every proof. It is only a label, equal on both
/// sides; it never comes from a request. Where root's address of the server
/// cannot be one (none is set, or plain http over a network), it is this
/// computer: `koval` then works on the server or through an SSH tunnel, and an
/// upgrade locks nobody out.
pub fn address(get: &dyn Fn(&str) -> Option<String>) -> String {
    let public = get("KOVAL_PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_string());
    if let Some(sound) = public.filter(|u| server_is_sound(u)) {
        return sound;
    }
    match port(get) {
        80 => "http://127.0.0.1".to_string(),
        port => format!("http://127.0.0.1:{port}"),
    }
}

fn port(get: &dyn Fn(&str) -> Option<String>) -> u16 {
    get("KOVAL_PORT").and_then(|p| p.parse().ok()).unwrap_or(8080)
}

/// The command that leads from another computer to [`address`], when that is
/// this one.
fn tunnel(get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if !address(get).starts_with("http://127.0.0.1") {
        return None;
    }
    let port = port(get);
    // Where the server listens, as seen from itself.
    let to = match get("KOVAL_BIND").and_then(|b| b.parse::<std::net::IpAddr>().ok()) {
        Some(ip) if !ip.is_unspecified() => std::net::SocketAddr::new(ip, port).to_string(),
        _ => format!("127.0.0.1:{port}"),
    };
    Some(format!("ssh -L {port}:{to} SERVER"))
}

/// Guards the codes. It lies with the signing keys, not with the database, so
/// that one stolen copy does not hold both.
pub struct Key(hmac::Key);

impl Key {
    /// Reads the key, or makes it when there is none.
    pub fn open(dir: &Path, database: &Path) -> Result<Key, Text> {
        let path = dir.join(KEY_FILE);
        let failed = |path: &Path, e: &std::io::Error| text!("{path}: {why}", path = path.display(), why = koval_lang::io(e));
        if let Err(e) = std::fs::symlink_metadata(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(failed(&path, &e));
            }
            make_key(dir, &path, database).map_err(|e| failed(&path, &e))?;
        }
        let bytes = Zeroizing::new(std::fs::read(&path).map_err(|e| failed(&path, &e))?);
        if bytes.len() != KEY_LEN {
            return Err(text!("{path} is damaged: codes and phone codes made with it cannot be checked", path = path.display()));
        }
        Ok(Key(hmac::Key::new(hmac::HMAC_SHA384, &bytes)))
    }

    fn of_code(&self, code: &str) -> String {
        let typed: String = code.chars().filter(|c| !matches!(c, '-' | ' ')).take(2 * CODE_LEN).collect::<String>().to_ascii_uppercase();
        koval_provenance::hex(hmac::sign(&self.0, format!("code\0{typed}").as_bytes()).as_ref())
    }
}

/// Complete or not there at all, and never over a key that appeared meanwhile.
fn make_key(dir: &Path, path: &Path, database: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
    // Root may run the command; the service has to read the key.
    let owner = std::fs::metadata(database)?;
    let give = |p: &Path| match std::fs::metadata(p)?.uid() {
        uid if uid == owner.uid() => Ok(()),
        _ => std::os::unix::fs::chown(p, Some(owner.uid()), Some(owner.gid())),
    };
    if !dir.exists() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        give(dir)?;
    }
    let tmp = dir.join(format!(".{KEY_FILE}.{}", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        SystemRandom::new().fill(&mut bytes[..]).map_err(|_| std::io::Error::other("no random source"))?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        file.write_all(&bytes[..])?;
        file.sync_all()?;
        give(&tmp)?;
        match std::fs::hard_link(&tmp, path) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
            _ => std::fs::File::open(dir)?.sync_all(),
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    written
}

/// `XXXX-XXXX`. 32 divides 256, so every symbol is as likely as any other.
fn new_code() -> Result<String, Text> {
    let mut bytes = [0u8; CODE_LEN];
    SystemRandom::new().fill(&mut bytes).map_err(|_| text!("there is no random source"))?;
    let mut code: String = bytes.iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    code.insert(CODE_LEN / 2, '-');
    Ok(code)
}

fn begin(conn: &Connection) -> Result<Transaction<'_>, rusqlite::Error> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

/// A new code for one person; an earlier one of theirs ends. `by`: the
/// administrator who made it, `None` for root. In the caller's transaction.
fn make_code_in(tx: &Connection, key: &Key, issuer: &str, subject: &str, by: Option<i64>, now: i64) -> Result<String, Text> {
    let code = new_code()?;
    let store = || -> Result<(), rusqlite::Error> {
        tx.execute("UPDATE factor_codes SET ended_at = ?3 WHERE issuer = ?1 AND subject = ?2 AND used_at IS NULL AND ended_at IS NULL", params![issuer, subject, now])?;
        tx.execute(
            "INSERT INTO factor_codes (issuer, subject, code_hash, made_at, until, made_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![issuer, subject, key.of_code(&code), now, now + CODE_TTL_S, by],
        )?;
        // No note, no code.
        tx.execute("INSERT INTO log_notes (kind, person, num) VALUES ('factor.code', ?1, ?2)", params![by, tx.last_insert_rowid()]).map(drop)
    };
    store().map_err(database)?;
    Ok(code)
}

fn database(e: rusqlite::Error) -> Text {
    text!("the database failed: {why}", why = e)
}

/// `server admin factor code --person NUMBER`: what root reads.
pub fn code_by_root(conn: &Connection, keys: &Path, issuer: &str, subject: &str, get: &dyn Fn(&str) -> Option<String>) -> Result<Vec<Text>, Text> {
    if subject.is_empty() || subject.len() > MAX_SUBJECT || subject.trim() != subject || subject.chars().any(crate::passes::invisible) {
        return Err(text!("--person needs the person's number at the identity provider: one line of at most {most} characters", most = MAX_SUBJECT));
    }
    let key = Key::open(keys, &PathBuf::from(get("KOVAL_DB").unwrap_or_else(|| "koval.db".to_string())))?;
    let tx = begin(conn).map_err(database)?;
    let code = make_code_in(&tx, &key, issuer, subject, None, crate::clock::unix_now())?;
    tx.commit().map_err(database)?;
    let address = address(get);
    let mut said = vec![
        text!("One-time code for the second factor of person {subject} at {issuer}:", subject, issuer),
        Text::verbatim(format!("\n    {code}\n")),
        text!("It works once, for 10 minutes, and only for this person. An earlier code of theirs has ended."),
        text!("They sign in on their own computer (koval login), then type: koval computer add"),
        text!("The server's address there: {address}", address),
    ];
    if let Some(command) = tunnel(get) {
        said.push(text!("From another computer this needs a tunnel, open for as long as it is used: {command}", command));
    }
    Ok(said)
}

/// `server admin account unblock NUMBER`. Root's way back when nobody is left
/// who could approve it.
pub fn unblock_by_root(conn: &Connection, id: &str) -> Result<Text, Text> {
    let id: i64 = id.parse().map_err(|_| text!("the number of an account is needed, as the list of accounts shows it"))?;
    let tx = begin(conn).map_err(database)?;
    let outcome = crate::db::restore_in(&tx, id, "root", &crate::clock::now_stored()).map_err(database)?;
    match outcome {
        crate::db::RestoreOutcome::Restored => {}
        crate::db::RestoreOutcome::AlreadyActive => return Err(text!("account {id} is not blocked", id)),
        crate::db::RestoreOutcome::NotAPrincipal => return Err(text!("{id} is no account of a person or a program: a token that was revoked stays revoked", id)),
        crate::db::RestoreOutcome::NotFound => return Err(text!("there is no account {id}", id)),
    }
    tx.execute("INSERT INTO log_notes (kind, person) VALUES ('account.unblocked', ?1)", [id]).map_err(database)?;
    let who: String = tx.query_row("SELECT subject FROM tokens WHERE id = ?1", [id], |r| r.get(0)).map_err(database)?;
    tx.commit().map_err(database)?;
    Ok(text!("Account {id} (person {who}) can sign in again. Its earlier jobs, webhooks, codes and invitations stay ended.", id, who))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_in_proofs_is_always_a_sound_one() {
        let of = |all: &[(&str, &str)]| {
            let get = |k: &str| all.iter().find(|a| a.0 == k).map(|a| a.1.to_string());
            (address(&get), tunnel(&get))
        };
        for (settings, want, through) in [
            (&[][..], "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
            (&[("KOVAL_PORT", "80")], "http://127.0.0.1", Some("ssh -L 80:127.0.0.1:80 SERVER")),
            (&[("KOVAL_PUBLIC_URL", "https://k.example/")], "https://k.example", None),
            (&[("KOVAL_PUBLIC_URL", "https://K.example")], "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
            // As deploy/setup.sh writes it: the server does not listen on 127.0.0.1.
            (&[("KOVAL_BIND", "192.168.1.5"), ("KOVAL_PORT", "8090"), ("KOVAL_PUBLIC_URL", "http://192.168.1.5:8090")], "http://127.0.0.1:8090", Some("ssh -L 8090:192.168.1.5:8090 SERVER")),
            (&[("KOVAL_BIND", "::")], "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
        ] {
            let (address, command) = of(settings);
            assert_eq!((address.as_str(), command.as_deref()), (want, through), "{settings:?}");
            assert!(server_is_sound(&address));
        }
    }

    #[test]
    fn a_damaged_key_is_not_replaced() {
        let dir = std::env::temp_dir().join(format!("koval_factor_key_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (keys, db) = (dir.join("keys"), dir.join("db"));
        std::fs::write(&db, "").unwrap();
        let first = Key::open(&keys, &db).unwrap().of_code("ABCD-EFGH");
        assert_eq!(Key::open(&keys, &db).unwrap().of_code(" abcd efgh"), first);
        std::fs::write(keys.join(KEY_FILE), "short").unwrap();
        assert!(Key::open(&keys, &db).is_err());
        assert_eq!(std::fs::read(keys.join(KEY_FILE)).unwrap(), b"short");
        assert_eq!(std::fs::read_dir(&keys).unwrap().count(), 1, "nothing half-written stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
