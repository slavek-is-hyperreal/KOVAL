//! Phone codes as a factor (`crate::phone_code` calculates them): where their
//! secrets lie, how one is set up, and how a typed code is checked.
//!
//! The secrets lie in the database, each encrypted under a key in a file that
//! must not lie in the folder of the database: one stolen copy does not hold
//! both. Without that key no phone code counts, and nobody counts as having one.
//!
//! A code is used up in the transaction of what it opens. That may be taken
//! back, so this process remembers each state too ([`Phones::newest`]): a code
//! never works a second time, and a wrong one stays counted.

use crate::factors::{begin, note, person, read_secret, use_code, No, Service, Try, CODE_TTL_S};
use crate::acts::factor::{NoProof, Used};
use crate::logbook::Logbook;
use crate::parts::Sender;
use crate::phone_code::{Answer, Secret, State, SECRET_LEN, STEP_S};
use koval_lang::{text, Text};
use koval_provenance::proof::{server_parts, KeyId, Level, PUBLIC_KEY_LEN};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use rusqlite::{params, Connection, OptionalExtension as _};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// The file of the key; without it there are no phone codes.
pub const SETTING: &str = "KOVAL_PHONE_KEY_FILE";
/// Which key the server has used, and where its file is.
const KEY_FACT: &str = "phone_key";
const FILE_FACT: &str = "phone_key_file";
const PURPOSE: &str = "koval phone code v1";

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS factor_phones (
            factor INTEGER PRIMARY KEY REFERENCES factors(id),
            secret BLOB NOT NULL,
            last_step INTEGER,
            wrong INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS factor_setups (
            person INTEGER PRIMARY KEY REFERENCES tokens(id),
            id TEXT NOT NULL,
            secret BLOB NOT NULL,
            until INTEGER NOT NULL,
            wrong INTEGER NOT NULL DEFAULT 0
        );",
    )?;
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('factors') WHERE name = 'off_at'", [], |r| r.get(0))?;
    if !there {
        conn.execute("ALTER TABLE factors ADD COLUMN off_at INTEGER", [])?;
    }
    Ok(())
}

/// The key under which the secrets lie in the database.
struct Key(LessSafeKey);

impl Key {
    fn read(path: &Path, owner: u32) -> Result<(Key, String), Text> {
        let bytes = read_secret(path, owner)?;
        let print = koval_provenance::hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA384, &bytes), b"which phone key").as_ref());
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| text!("{path} is damaged: put the old file back", path = path.display()))?;
        Ok((Key(LessSafeKey::new(key)), print))
    }

    /// Bound to its person: moved to another row, it opens nothing.
    fn aad(issuer: &str, subject: &str) -> Vec<u8> {
        [PURPOSE, issuer, subject].iter().flat_map(|f| (f.len() as u64).to_be_bytes().into_iter().chain(f.bytes())).collect()
    }

    fn lock(&self, secret: &Secret, issuer: &str, subject: &str) -> Option<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).ok()?;
        let mut data = Zeroizing::new(secret.bytes().to_vec());
        let tag = self.0.seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(Key::aad(issuer, subject)), &mut data).ok()?;
        Some([&nonce[..], &data, tag.as_ref()].concat())
    }

    fn unlock(&self, kept: &[u8], issuer: &str, subject: &str) -> Option<Secret> {
        let (nonce, data) = kept.split_at_checked(NONCE_LEN)?;
        let mut data = Zeroizing::new(data.to_vec());
        let plain = self.0.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::from(Key::aad(issuer, subject)), &mut data).ok()?;
        Some(Secret::from_bytes(<&[u8; SECRET_LEN]>::try_from(&*plain).ok()?))
    }
}

type Wall = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The phone codes of this server while it runs.
pub struct Phones {
    key: Option<Key>,
    wall: Wall,
    /// Codes of before the start do not count: what the last process took may
    /// not have reached the database, or an older one was put back.
    started: i64,
    /// The newest state of each factor, by its number.
    states: Mutex<HashMap<i64, State>>,
    /// Wrong codes before the last right one, until an answer tells the person.
    wrong: Mutex<HashMap<i64, u8>>,
}

impl Default for Phones {
    /// Without a key.
    fn default() -> Phones {
        Phones { key: None, wall: Arc::new(crate::clock::unix_now), started: crate::clock::unix_now(), states: Default::default(), wrong: Default::default() }
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where a path leads, as far as it exists.
fn real(path: &Path) -> Option<PathBuf> {
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    path.ancestors().find_map(|a| Some(a.canonicalize().ok()?.join(path.strip_prefix(a).ok()?)))
}

fn fact(conn: &Connection, name: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT value FROM server_facts WHERE name = ?1", [name], |r| r.get(0)).optional()
}

impl Phones {
    /// At the start of the server. `Err`: why there are none, though the
    /// setting is there or somebody has one.
    pub fn start(conn: &Connection, database: &Path, get: &dyn Fn(&str) -> Option<String>) -> Result<(Phones, Option<Text>), rusqlite::Error> {
        let known = fact(conn, KEY_FACT)?;
        let Some(path) = get(SETTING).filter(|p| !p.trim().is_empty()).map(|p| PathBuf::from(p.trim())) else {
            let some: bool = conn.query_row("SELECT COUNT(*) > 0 FROM factors WHERE kind = 'phone' AND removed_at IS NULL", [], |r| r.get(0))?;
            return Ok((Phones::default(), some.then(|| text!("{setting} is not set", setting = SETTING))));
        };
        match open_or_make(&path, known.as_deref(), database) {
            Err(why) => Ok((Phones::default(), Some(why))),
            Ok((key, print)) => {
                for (name, value) in [(KEY_FACT, print), (FILE_FACT, path.display().to_string())] {
                    conn.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES (?1, ?2)", [name, &value])?;
                }
                Ok((Phones { key: Some(key), ..Phones::default() }, None))
            }
        }
    }

    /// For a command of root while no server runs: the key of the last start.
    pub fn again(conn: &Connection) -> Phones {
        let known = || Some((fact(conn, KEY_FACT).ok()??, fact(conn, FILE_FACT).ok()??));
        let key = known().and_then(|(print, path)| Key::read(Path::new(&path), crate::factors::me()).ok().filter(|k| k.1 == print)).map(|k| k.0);
        Phones { key, ..Phones::default() }
    }

    #[cfg(test)]
    pub fn with_clock(mut self, wall: Wall) -> Phones {
        self.started = wall() - 3600;
        self.wall = wall;
        self
    }

    pub fn is_there(&self) -> bool {
        self.key.is_some()
    }

    /// The state to go by: the database may have lost the newest one.
    fn newest(&self, factor: i64, stored: State) -> State {
        let mut state = locked(&self.states).get(&factor).copied().unwrap_or(stored);
        let before = u64::try_from(self.started.div_euclid(STEP_S)).unwrap_or(0);
        state.last_step = Some(state.last_step.unwrap_or(0).max(before));
        state
    }

    /// How many wrong codes were typed before the right one just now; told once.
    pub fn take_wrong(&self, person: i64) -> Option<u8> {
        locked(&self.wrong).remove(&person)
    }
}

fn open_or_make(path: &Path, known: Option<&str>, database: &Path) -> Result<(Key, String), Text> {
    let shown = path.display();
    if !path.is_absolute() {
        return Err(text!("{setting} must be a path from the root folder: {path}", setting = SETTING, path = shown));
    }
    let beside = std::path::absolute(database).ok().and_then(|d| real(d.parent()?));
    match (real(path), beside) {
        (Some(key), Some(folder)) if !key.starts_with(&folder) => {}
        _ => return Err(text!("{path} lies in the folder of the database, or its place cannot be told: a copy of that folder would hold the secrets of the phones and their key. Name another folder", path = shown)),
    }
    // Made once; a lost key is never replaced without a word, because
    // no phone code of before could be checked any more.
    if known.is_none() {
        crate::factors::make_once(path)?;
    }
    let (key, print) = Key::read(path, crate::factors::me())?;
    if known.is_some_and(|k| k != print) {
        return Err(text!("{path} is not the key this server used before: put the old file back", path = shown));
    }
    Ok((key, print))
}

/// A phone that waits for its first code. Shown once.
pub struct Setup {
    /// Random; whoever has only the sign-in cannot spoil the setting up.
    pub id: String,
    pub secret: Zeroizing<String>,
    pub otpauth: Zeroizing<String>,
    pub until: i64,
}

struct Phone {
    factor: i64,
    secret: Vec<u8>,
    state: State,
    off: bool,
}

fn phone_of(conn: &Connection, person: i64) -> Result<Option<Phone>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, secret, last_step, wrong, off_at IS NOT NULL FROM factors JOIN factor_phones ON factor = id
         WHERE person = ?1 AND kind = 'phone' AND removed_at IS NULL ORDER BY id DESC LIMIT 1",
        [person],
        |r| {
            let (last, wrong): (Option<i64>, i64) = (r.get(2)?, r.get(3)?);
            Ok(Phone { factor: r.get(0)?, secret: r.get(1)?, state: State { last_step: last.and_then(|s| u64::try_from(s).ok()), wrong: u8::try_from(wrong).unwrap_or(u8::MAX) }, off: r.get(4)? })
        },
    )
    .optional()
}

fn random_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(koval_provenance::hex(&bytes))
}

impl Service {
    /// Checks a typed code and uses it up, in the caller's transaction, which is
    /// committed also after a refusal. Whether it comes from a protected place
    /// was asked before.
    pub(crate) fn typed(&self, tx: &Connection, person: i64, code: &str) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        let Some(phone) = phone_of(tx, person)? else { return Ok(Err(NoProof::NoFactor)) };
        let Some(key) = &self.phones.key else { return Ok(Err(NoProof::Unavailable)) };
        let mut state = self.phones.newest(phone.factor, phone.state);
        if phone.off || state.is_off() {
            self.switch_off(tx, person, phone.factor)?;
            return Ok(Err(NoProof::PhoneOff));
        }
        let (issuer, subject) = crate::factors::person(tx, person)?;
        let Some(secret) = key.unlock(&phone.secret, &issuer, &subject) else {
            tracing::error!("factor {}: the secret of this phone cannot be read with the key of the server", phone.factor);
            return Ok(Err(NoProof::Unavailable));
        };
        let now = (self.phones.wall)();
        let answer = state.check(&secret, code, now);
        // First here: whatever becomes of the transaction, it was used.
        locked(&self.phones.states).insert(phone.factor, state);
        tx.execute("UPDATE factor_phones SET last_step = ?2, wrong = ?3 WHERE factor = ?1", params![phone.factor, state.last_step.and_then(|s| i64::try_from(s).ok()), state.wrong])?;
        Ok(match answer {
            Answer::Right { wrong_before } => {
                tx.execute("UPDATE factors SET used_at = ?2 WHERE id = ?1", params![phone.factor, now])?;
                if wrong_before > 0 {
                    locked(&self.phones.wrong).insert(person, wrong_before);
                }
                Ok(Used { factor: koval_log::event::Factor::Phone, id: format!("phone {}, step {}", phone.factor, state.last_step.unwrap_or(0)) })
            }
            Answer::Malformed | Answer::Used | Answer::Wrong => Err(NoProof::Wrong),
            Answer::SwitchedOff | Answer::Off => {
                self.switch_off(tx, person, phone.factor)?;
                Err(NoProof::PhoneOff)
            }
        })
    }

    /// For good: only a new one works again. What was opened with it closes.
    fn switch_off(&self, tx: &Connection, person: i64, factor: i64) -> Result<(), rusqlite::Error> {
        if tx.execute("UPDATE factors SET off_at = ?2 WHERE id = ?1 AND off_at IS NULL", params![factor, (self.phones.wall)()])? == 1 {
            note(tx, "factor.off", person, factor, None)?;
        }
        self.parts.close_with(factor);
        Ok(())
    }

    /// Begins a new phone with a one-time code. An older one goes on working
    /// until the new one is confirmed.
    pub fn begin_phone(&self, conn: &Mutex<Connection>, by: &Try, log: &Logbook) -> Result<Setup, No> {
        let (Some(guard), Some(key)) = (&self.key, &self.phones.key) else { return Err(No::Unavailable) };
        let conn = locked(conn);
        let tx = begin(&conn)?;
        if !crate::db::principal_is_active(&tx, by.person, crate::clock::now())? {
            return Err(No::Code);
        }
        if !log.may_give() {
            return Err(No::Log);
        }
        let (issuer, subject) = person(&tx, by.person)?;
        let secret = Secret::generate().map_err(|e| No::Failed(e.to_string()))?;
        let (Some(id), Some(kept)) = (random_id(), key.lock(&secret, &issuer, &subject)) else { return Err(No::Failed("no random source".into())) };
        if !use_code(&tx, guard, &issuer, &subject, by, crate::clock::unix_now())? {
            tx.commit()?;
            return Err(No::Code);
        }
        let until = (self.phones.wall)() + CODE_TTL_S;
        tx.execute("INSERT OR REPLACE INTO factor_setups (person, id, secret, until) VALUES (?1, ?2, ?3, ?4)", params![by.person, id, kept, until])?;
        let name: String = tx.query_row("SELECT name FROM tokens WHERE id = ?1", [by.person], |r| r.get(0))?;
        tx.commit()?;
        let name = crate::passes::clean_name(name.strip_prefix("oidc:").unwrap_or(&name));
        let address = server_parts(self.name()).0;
        let server = address.split_once("://").map_or(address, |s| s.1);
        Ok(Setup { id, secret: secret.base32(), otpauth: secret.otpauth(&format!("KOVAL {server}"), &name), until })
    }

    /// The first code of the new phone. From now on it works, and an older one
    /// of the same person does not. Gives the number of the factor.
    pub fn confirm_phone(&self, conn: &Mutex<Connection>, by: i64, setup: &str, code: &str, log: &Logbook) -> Result<i64, No> {
        let Some(key) = &self.phones.key else { return Err(No::Unavailable) };
        let now = (self.phones.wall)();
        let conn = locked(conn);
        let tx = begin(&conn)?;
        let waits: Option<(String, Vec<u8>, u8)> = tx
            .query_row("SELECT id, secret, wrong FROM factor_setups WHERE person = ?1 AND until > ?2", params![by, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        // Not counted: whoever does not have the number has not set it up.
        let Some((_, kept, wrong)) = waits.filter(|w| bool::from(w.0.as_bytes().ct_eq(setup.as_bytes()))) else { return Err(No::NoSetup) };
        if !crate::db::principal_is_active(&tx, by, crate::clock::now())? {
            return Err(No::NoSetup);
        }
        if !log.may_give() {
            return Err(No::Log);
        }
        let (issuer, subject) = person(&tx, by)?;
        let secret = key.unlock(&kept, &issuer, &subject).ok_or(No::Unavailable)?;
        let mut state = State { last_step: None, wrong };
        if !matches!(state.check(&secret, code, now), Answer::Right { .. }) {
            if state.is_off() {
                tx.execute("DELETE FROM factor_setups WHERE person = ?1", [by])?;
            } else {
                tx.execute("UPDATE factor_setups SET wrong = ?2 WHERE person = ?1", params![by, state.wrong])?;
            }
            tx.commit()?;
            return Err(No::PhoneCode);
        }
        let first: bool = tx.query_row("SELECT COUNT(*) = 0 FROM factors WHERE person = ?1", [by], |r| r.get(0))?;
        let old: Vec<i64> = tx.prepare("SELECT id FROM factors WHERE person = ?1 AND kind = 'phone' AND removed_at IS NULL")?.query_map([by], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for id in &old {
            tx.execute("UPDATE factors SET removed_at = ?2 WHERE id = ?1", params![id, now])?;
            tx.execute("DELETE FROM factor_phones WHERE factor = ?1", [id])?;
            note(&tx, "factor.removed", by, *id, None)?;
        }
        tx.execute("INSERT INTO factors (person, kind, name, address, made_at) VALUES (?1, 'phone', 'phone', ?2, ?3)", params![by, self.name(), now])?;
        let id = tx.last_insert_rowid();
        tx.execute("INSERT INTO factor_phones (factor, secret, last_step) VALUES (?1, ?2, ?3)", params![id, kept, state.last_step.and_then(|s| i64::try_from(s).ok())])?;
        tx.execute("DELETE FROM factor_setups WHERE person = ?1", [by])?;
        note(&tx, "factor.added", by, id, Some(if first { "first" } else { "further" }))?;
        tx.commit()?;
        old.iter().for_each(|id| self.parts.close_with(*id));
        Ok(id)
    }

    /// Opens the administrator's part for a session of the panel, whose fresh
    /// public key is `key`. `panel`: the panel's own key that signed this.
    pub fn open_by_phone(&self, conn: &Mutex<Connection>, of: Sender, panel: KeyId, key: &[u8], code: &str, log: &Logbook) -> Result<(), No> {
        if key.len() != PUBLIC_KEY_LEN {
            return Err(No::Form("The key is not a public key of ML-DSA-87."));
        }
        let session = KeyId::of(key);
        let conn = locked(conn);
        let known: bool = conn.query_row("SELECT COUNT(*) > 0 FROM factors WHERE key_id = ?1", [session.to_string()], |r| r.get(0))?;
        if session == panel || known || self.parts.is_open(&session) {
            return Err(No::Form("The key of a session must be a new one."));
        }
        let tx = begin(&conn)?;
        if !crate::db::principal_is_active(&tx, of.person, crate::clock::now())? {
            return Err(No::NoFactor);
        }
        if !log.may_give() {
            return Err(No::Log);
        }
        let used = self.typed(&tx, of.person, code)?;
        let new = match &used {
            Ok(used) => tx.execute("INSERT OR IGNORE INTO act_proofs (proof, used_at) VALUES (?1, ?2)", params![used.id, crate::clock::unix_now()])? == 1,
            Err(_) => false,
        };
        let factor: Option<i64> = phone_of(&tx, of.person)?.map(|p| p.factor);
        tx.commit()?;
        match used {
            Ok(_) if new => {}
            Ok(_) | Err(NoProof::Wrong) => return Err(No::PhoneCode),
            Err(NoProof::PhoneOff) => return Err(No::PhoneOff),
            Err(NoProof::Unavailable) => return Err(No::Unavailable),
            Err(_) => return Err(No::NoFactor),
        }
        self.parts.add(of, factor.unwrap_or(0), Level::Full, key, Some(panel), log);
        Ok(())
    }
}

#[cfg(test)]
#[path = "phones_tests.rs"]
mod tests;
