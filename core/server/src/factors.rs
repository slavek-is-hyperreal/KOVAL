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
use std::net::SocketAddr;
use std::path::Path;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

use crate::acts::act::quoted;
use crate::acts::factor::{Confirm, Factors, NoProof, Proof, Purpose, Used};
use crate::logbook::Logbook;
use crate::parts::Parts;
use crate::phones::Phones;
use koval_lang::{text, Text};
use koval_provenance::proof::{identity_is_sound, server_is_sound, server_name, Act, ActProof, Person, Refusal, MAX_AGE_S, MAX_AHEAD_S, PUBLIC_KEY_LEN};
use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use rusqlite::{params, Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use zeroize::Zeroizing;

/// So many wrong codes while one is open are told to root. They do not end it:
/// 40 random bits in ten minutes need no such limit (a thief of the sign-in
/// has some 200 tries in the rate limit), and it would let just that thief
/// keep the person from enrolling.
pub const TRIES: i64 = 5;
/// Computers of one person at a time.
pub const COMPUTERS: i64 = 10;
const MAX_NAME: usize = 64;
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
    // `wrong`: codes the person typed that were none; `typed_by`: somebody else
    // who typed this one; `told`: root has read about it.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS server_facts (name TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS factor_codes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            issuer TEXT NOT NULL,
            subject TEXT NOT NULL,
            code_hash TEXT NOT NULL,
            made_at INTEGER NOT NULL,
            until INTEGER NOT NULL,
            made_by INTEGER REFERENCES tokens(id),
            used_at INTEGER,
            ended_at INTEGER,
            wrong INTEGER NOT NULL DEFAULT 0,
            typed_by INTEGER REFERENCES tokens(id),
            told INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS factors (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            person INTEGER NOT NULL REFERENCES tokens(id),
            kind TEXT NOT NULL CHECK (kind IN ('computer', 'phone')),
            name TEXT NOT NULL,
            public_key BLOB,
            key_id TEXT UNIQUE,
            address TEXT NOT NULL,
            made_at INTEGER NOT NULL,
            used_at INTEGER,
            removed_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_factors_person ON factors(person);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_factor_codes_open ON factor_codes(issuer, subject) WHERE used_at IS NULL AND ended_at IS NULL;",
    )?;
    crate::phones::migrate(conn)
}

/// What root's commands and the next start have to know about this server.
/// They are other processes, called with the database and nothing else, so
/// the server writes it there at each start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub issuer: String,
    /// Where a person's number stands in a token.
    pub subject_at: String,
    /// The address that stands in every proof.
    pub address: String,
    /// Where the server listens, when from another computer only a tunnel
    /// leads to that address; else empty.
    pub listens: String,
    /// The file of [`Key`], and which key it held.
    pub key_file: String,
    pub key: String,
    /// Random, made at the first start; tells servers with one address apart.
    pub identity: String,
}

const FACTS: [&str; 7] = ["issuer", "subject_at", "address", "listens", "key_file", "key", "identity"];

impl Facts {
    /// `None`: no server of this version has run on this database.
    pub fn read(conn: &Connection) -> Result<Option<Facts>, rusqlite::Error> {
        let mut all = Vec::new();
        for name in FACTS {
            all.push(conn.query_row("SELECT value FROM server_facts WHERE name = ?1", [name], |r| r.get::<_, String>(0)).optional()?);
        }
        let mut all = all.into_iter();
        let mut next = || all.next().flatten();
        Ok((|| {
            Some(Facts { issuer: next()?, subject_at: next()?, address: next()?, listens: next()?, key_file: next()?, key: next()?, identity: next().unwrap_or_default() })
        })())
    }

    /// The database belongs to the service, and root reads this on a terminal
    /// and copies a command from it.
    fn check(&self) -> Result<(), Text> {
        // Each is one line, but for the list of claims.
        let lines = [&self.issuer, &self.address, &self.listens, &self.key_file, &self.key, &self.identity].into_iter().map(String::as_str).chain(self.subject_at.split('\n'));
        if lines.flat_map(str::chars).all(|c| !crate::passes::invisible(c)) && server_is_sound(&self.address) && identity_is_sound(&self.identity) && (self.listens.is_empty() || self.listens.parse::<SocketAddr>().is_ok()) {
            return Ok(());
        }
        Err(text!("what the database says about this server is damaged: start the server again, then ask again"))
    }

    /// What stands in every proof.
    pub fn name(&self) -> String {
        server_name(&self.address, &self.identity)
    }

    fn tunnel(&self) -> Option<String> {
        let to: SocketAddr = self.listens.parse().ok()?;
        let usual = if self.address.starts_with("https:") { 443 } else { 80 };
        let port = self.address.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(usual);
        Some(format!("ssh -L {port}:{to} SERVER"))
    }

    fn write(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        let tx = begin(conn)?;
        let values = [self.issuer.as_str(), &self.subject_at, &self.address, &self.listens, &self.key_file, &self.key, &self.identity];
        for (name, value) in FACTS.iter().zip(values) {
            tx.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES (?1, ?2)", [*name, value])?;
        }
        tx.commit()
    }
}

/// The start of the server, once its port is known. The second is the key, or
/// why there is none: then no code can be made or used, and all else goes on.
pub(crate) fn start(conn: &Connection, keys: &Path, issuer: &str, subject_at: &str, port: u16, get: &dyn Fn(&str) -> Option<String>) -> Result<(Facts, Result<Key, Text>), rusqlite::Error> {
    let before = Facts::read(conn)?;
    let identity = conn.query_row("SELECT value FROM server_facts WHERE name = 'identity'", [], |r| r.get::<_, String>(0)).optional()?.filter(|i| identity_is_sound(i));
    let path = std::path::absolute(keys.join(KEY_FILE)).unwrap_or_else(|_| keys.join(KEY_FILE));
    let known = before.map(|f| f.key).filter(|k| !k.is_empty());
    let key = match known {
        // Made once; a lost key is never replaced without a word, because
        // what was made with it could not be checked any more.
        Some(ref k) => Key::open(&path, k, me()),
        None => Key::first(&path, me()),
    };
    let facts = Facts {
        issuer: issuer.to_string(),
        subject_at: subject_at.to_string(),
        address: address(get, port),
        listens: listens(get, port),
        key_file: path.display().to_string(),
        key: known.or_else(|| key.as_ref().ok().map(Key::fingerprint)).unwrap_or_default(),
        identity: match identity {
            Some(i) => i,
            None => new_identity()?,
        },
    };
    facts.write(conn)?;
    Ok((facts, key))
}

/// Whether a file of `uid` with these permissions is `owner`'s and nobody
/// else can read or change it.
fn is_for(mode: u32, uid: u32, owner: u32) -> bool {
    uid == owner && mode & 0o077 == 0
}

/// The user this process works as.
pub(crate) fn me() -> u32 {
    // SAFETY: geteuid has no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

/// The address that stands in every proof. It is only a label, equal on both
/// sides; it never comes from a request. Where root's address of the server
/// cannot be one (none is set, or plain http over a network), it is this
/// computer: `koval` then works on the server or through an SSH tunnel, and an
/// upgrade locks nobody out.
fn address(get: &dyn Fn(&str) -> Option<String>, port: u16) -> String {
    let public = get("KOVAL_PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_string());
    match public.filter(|u| server_is_sound(u)) {
        Some(sound) => sound,
        None if port == 80 => "http://127.0.0.1".to_string(),
        None => format!("http://127.0.0.1:{port}"),
    }
}

/// Whether an address is only good on the computer it is used on.
fn is_local(address: &str) -> bool {
    let rest = address.split_once("://").map_or("", |r| r.1);
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|h| rest.strip_prefix(h).is_some_and(|p| p.is_empty() || p.starts_with(':')))
}

/// Where the server listens, as seen from itself; empty when other computers
/// reach [`address`] without a tunnel.
fn listens(get: &dyn Fn(&str) -> Option<String>, port: u16) -> String {
    if !is_local(&address(get, port)) {
        return String::new();
    }
    match get("KOVAL_BIND").and_then(|b| b.parse::<std::net::IpAddr>().ok()) {
        Some(ip) if !ip.is_unspecified() => SocketAddr::new(ip, port).to_string(),
        _ => format!("127.0.0.1:{port}"),
    }
}

/// Why `KOVAL_PUBLIC_URL` is not the address in proofs, for a warning.
pub fn address_warning(get: &dyn Fn(&str) -> Option<String>) -> Option<Text> {
    let given = get("KOVAL_PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_string()).filter(|u| !u.is_empty() && !server_is_sound(u))?;
    let given: String = given.chars().filter(|c| !crate::passes::invisible(*c)).collect();
    Some(text!("KOVAL_PUBLIC_URL ({given}) cannot be the address for the second factor: that needs https://NAME or https://NAME:PORT, in lower case, without the usual port. Until then a second factor works only on this computer or through an SSH tunnel.", given))
}

/// After the role file was read again: root's command and the next start go by
/// the provider in force.
pub fn follow_provider(conn: &Connection, issuer: &str, subject_at: &str) -> Result<(), rusqlite::Error> {
    let tx = begin(conn)?;
    for (name, value) in [("issuer", issuer), ("subject_at", subject_at)] {
        tx.execute("UPDATE server_facts SET value = ?2 WHERE name = ?1", [name, value])?;
    }
    tx.commit()
}

/// Guards the codes. It lies with the signing keys, not with the database, so
/// that one stolen copy does not hold both.
pub(crate) struct Key(hmac::Key);

impl Key {
    /// Reads the key and compares it with the one this server has used.
    /// `owner`: whose file it has to be.
    fn open(path: &Path, known: &str, owner: u32) -> Result<Key, Text> {
        let key = Key::read(path, owner)?;
        if key.fingerprint() != known {
            return Err(text!("{path} is not the key this server used before: put the old file back", path = path.display()));
        }
        Ok(key)
    }

    /// Makes the key, or takes one that is there already: a start that was
    /// killed may have left it. [`Self::read`] takes only the server's own.
    fn first(path: &Path, owner: u32) -> Result<Key, Text> {
        make_once(path)?;
        Key::read(path, owner)
    }

    fn read(path: &Path, owner: u32) -> Result<Key, Text> {
        Ok(Key(hmac::Key::new(hmac::HMAC_SHA384, &read_secret(path, owner)?)))
    }

    /// Which key it is; says nothing about its content.
    fn fingerprint(&self) -> String {
        koval_provenance::hex(hmac::sign(&self.0, b"which key").as_ref())
    }

    fn of_code(&self, code: &str) -> String {
        koval_provenance::hex(hmac::sign(&self.0, Key::typed(code).as_bytes()).as_ref())
    }

    /// Whether `stored` is of this code; takes as long for every wrong one.
    fn is_code(&self, code: &str, stored: &str) -> bool {
        koval_provenance::unhex(stored).is_some_and(|tag| hmac::verify(&self.0, Key::typed(code).as_bytes(), &tag).is_ok())
    }

    /// Capitals, without dashes and blanks, as the code was made.
    fn typed(code: &str) -> Zeroizing<String> {
        let mut typed = Zeroizing::new(String::from("code\0"));
        typed.extend(code.chars().filter(|c| !matches!(c, '-' | ' ')).take(2 * CODE_LEN).map(|c| c.to_ascii_uppercase()));
        typed
    }
}

/// Makes the file of a key where there is nothing.
pub(crate) fn make_once(path: &Path) -> Result<(), Text> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => make_key(path).map_err(|e| unusable(path, &e)),
        _ => Ok(()),
    }
}

/// The bytes of a key: only from a file that is `owner`'s alone.
pub(crate) fn read_secret(path: &Path, owner: u32) -> Result<Zeroizing<Vec<u8>>, Text> {
    use std::io::Read as _;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    let strange = || text!("{path} is not taken: it must be a file of the server's user that nobody else can read (0600, no link), in a folder that nobody else can change", path = path.display());
    // The folder may be reached through links that root has set; what
    // counts is who can put files into it.
    let dir = std::fs::metadata(path.parent().unwrap_or(Path::new("."))).map_err(|e| unusable(path, &e))?;
    if dir.mode() & 0o022 != 0 || ![owner, 0].contains(&dir.uid()) {
        return Err(strange());
    }
    // Without waiting for the other end of a pipe.
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|e| match e.raw_os_error() {
        Some(libc::ELOOP) => strange(),
        _ => unusable(path, &e),
    })?;
    let meta = file.metadata().map_err(|e| unusable(path, &e))?;
    if !meta.is_file() || !is_for(meta.mode(), meta.uid(), owner) {
        return Err(strange());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(KEY_LEN + 1));
    file.take(KEY_LEN as u64 + 1).read_to_end(&mut bytes).map_err(|e| unusable(path, &e))?;
    if bytes.len() != KEY_LEN {
        return Err(text!("{path} is damaged: put the old file back", path = path.display()));
    }
    Ok(bytes)
}

fn unusable(path: &Path, e: &std::io::Error) -> Text {
    text!("{path} cannot be used: {why}", path = path.display(), why = koval_lang::io(e))
}

/// Complete or not there at all, and never over a key that appeared meanwhile.
fn make_key(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let tmp = dir.join(format!(".{KEY_FILE}.{}", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        SystemRandom::new().fill(&mut bytes[..]).map_err(|_| std::io::Error::other("no random source"))?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        file.write_all(&bytes[..])?;
        file.sync_all()?;
        match std::fs::hard_link(&tmp, path) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
            _ => std::fs::File::open(dir)?.sync_all(),
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    written
}

fn new_identity() -> Result<String, rusqlite::Error> {
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).map_err(|_| rusqlite::Error::InvalidParameterName("no random source".into()))?;
    let symbols: Vec<char> = bytes.iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    Ok(symbols.chunks(4).map(String::from_iter).collect::<Vec<_>>().join("-"))
}

/// `XXXX-XXXX`. 32 divides 256, so every symbol is as likely as any other.
fn new_code() -> Result<String, Text> {
    let mut bytes = [0u8; CODE_LEN];
    SystemRandom::new().fill(&mut bytes).map_err(|_| text!("there is no random source"))?;
    let mut code: String = bytes.iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    code.insert(CODE_LEN / 2, '-');
    Ok(code)
}

pub(crate) fn begin(conn: &Connection) -> Result<Transaction<'_>, rusqlite::Error> {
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

/// What a computer may have signed for this: an approval in either language, as
/// the person has read it in one. Empty when nothing can be signed, because no
/// text was shown yet.
fn signed_acts<'a>(what: &Confirm<'a>) -> Vec<Act<'a>> {
    let (wish, person) = (what.wish, Person { issuer: what.issuer, subject: what.subject });
    match what.purpose {
        Purpose::Show => vec![Act::ShowText { wish, person }],
        Purpose::Refuse => vec![Act::Refuse { wish, person }],
        Purpose::Disown => vec![Act::Disown { wish, person }],
        Purpose::Approve { digest, en, pl } => {
            let snapshot: Option<[u8; 48]> = digest.strip_prefix("sha384:").and_then(koval_provenance::unhex).and_then(|b| b.try_into().ok());
            snapshot.into_iter().flat_map(|snapshot| [("en", en), ("pl", pl)].map(|(lang, text)| Act::Approve { wish, person, snapshot, lang, text })).collect()
        }
    }
}

impl Factors for Service {
    fn confirm(&self, tx: &Connection, what: &Confirm, proof: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        let text = match proof {
            Proof::Computer(text) => text,
            Proof::Phone(code) => return self.typed(tx, what.person, code),
        };
        if !self.works_for(tx, what.person)? {
            return Ok(Err(NoProof::NoFactor));
        }
        let Ok(read) = ActProof::read(text) else { return Ok(Err(NoProof::Wrong)) };
        let known: Option<(i64, Vec<u8>)> = tx
            .query_row(
                "SELECT id, public_key FROM factors WHERE key_id = ?1 AND person = ?2 AND kind = 'computer' AND removed_at IS NULL AND address = ?3",
                params![read.key_id().to_string(), what.person, self.name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, public_key)) = known else { return Ok(Err(NoProof::Wrong)) };
        // Which of them it is, before anything is used up.
        let Some(act) = signed_acts(what).into_iter().find(|a| read.signed_at(&public_key, a, &self.name).is_ok()) else { return Ok(Err(NoProof::Wrong)) };
        let now = crate::clock::unix_now();
        self.parts.note_time(tx, now)?;
        match read.verify(&public_key, &act, &self.name, now, &*self.parts.proofs_of(what.person)) {
            Ok(_) => {}
            Err(Refusal::Clock { ahead }) => return Ok(Err(NoProof::Clock { ahead })),
            Err(Refusal::JustStarted { wait }) => return Ok(Err(NoProof::Wait(u32::try_from(wait).unwrap_or(60)))),
            Err(Refusal::Busy) => return Ok(Err(NoProof::Wait(60))),
            Err(_) => return Ok(Err(NoProof::Wrong)),
        }
        tx.execute("UPDATE factors SET used_at = ?2 WHERE id = ?1", params![id, now])?;
        Ok(Ok(Used { factor: koval_log::event::Factor::Computer, id: proof_id(id, text) }))
    }

    fn works(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error> {
        self.works_for(conn, person)
    }

    fn in_use(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error> {
        in_use(conn, person, &self.name, self.phones.is_there())
    }

    fn blocked(&self, person: i64) {
        self.parts.close_of(person);
    }
}

/// Why a factor is not added.
#[derive(Debug)]
pub enum No {
    Form(&'static str),
    /// Not sent through `koval`.
    Program,
    /// Wrong, over, used, made for somebody else, or none at all: one answer.
    Code,
    Proof,
    /// The computer's clock minus the server's, in seconds.
    Clock { ahead: i64 },
    /// Too many tries from here, and this one is no right code.
    Crowded,
    /// A new proof in so many seconds will do.
    Wait(u32),
    KnownKey,
    TooMany,
    /// None of one's own with this number.
    NotFound,
    /// The last factor of the last administrator.
    Last,
    /// The key that guards codes is missing or wrong.
    Unavailable,
    /// Not from a protected place; nothing was looked at.
    Place,
    /// No phone waits for its first code under this number.
    NoSetup,
    /// A phone code that is wrong or was used before.
    PhoneCode,
    /// The phone code is off after ten wrong ones.
    PhoneOff,
    NoFactor,
    Log,
    Failed(String),
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> No {
        No::Failed(e.to_string())
    }
}

impl From<Refusal> for No {
    fn from(why: Refusal) -> No {
        match why {
            Refusal::Clock { ahead } => No::Clock { ahead },
            Refusal::JustStarted { wait } => No::Wait(u32::try_from(wait).unwrap_or(60)),
            Refusal::Busy => No::Wait(60),
            _ => No::Proof,
        }
    }
}

pub struct NewComputer<'a> {
    /// The row of the person who is signed in.
    pub person: i64,
    pub code: &'a str,
    pub name: &'a str,
    pub public_key: &'a [u8],
    pub proof: &'a str,
    /// See [`Room::Shared`].
    pub crowded: bool,
}

/// A try at a one-time code.
pub struct Try<'a> {
    /// The row of the person who is signed in.
    pub person: i64,
    pub code: &'a str,
    /// See [`Room::Shared`].
    pub crowded: bool,
}

/// The second factor of this server while it runs.
pub struct Service {
    /// See [`Facts::name`].
    name: String,
    pub(crate) key: Option<Key>,
    pub phones: Phones,
    tries: Mutex<HashMap<(i64, Door), Minute>>,
    pub parts: Parts,
}

/// Where a person has to show something before they have an open part. Each
/// has its own count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Door {
    /// A one-time code, for a new computer.
    Code,
    /// The proof of an added computer, for a part.
    Part,
    /// Either, through another program than `koval`: refused, and it takes
    /// nothing from the room of `koval`.
    Other,
}

/// Tries at one door in the name of one person within a minute.
struct Minute {
    since: Instant,
    at: Vec<(IpAddr, usize)>,
    shared: usize,
    /// The event log knows that there were too many.
    told: bool,
}

/// What a try is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Own,
    /// The room of its address is used up. It is looked at like any other; a
    /// wrong one is told to the log once a minute, not each time.
    Shared,
    /// Nothing is looked at.
    None,
}

/// So many addresses of a person have room of their own for tries.
const ADDRESSES: usize = 8;
/// Tries of one person within a minute beyond that, from everywhere.
const SHARED: usize = 1000;

impl Service {
    pub(crate) fn new(name: String, key: Result<Key, Text>) -> Service {
        Service { name, key: key.ok(), phones: Phones::default(), tries: Default::default(), parts: Parts::started_at(crate::clock::unix_now()) }
    }

    pub fn with_phones(mut self, phones: Phones) -> Service {
        self.phones = phones;
        self
    }

    pub fn with_parts(mut self, parts: Parts) -> Service {
        self.parts = parts;
        self
    }

    /// Counts a try.
    pub fn room(&self, door: Door, person: i64, from: IpAddr, limit: usize) -> Room {
        let mut all = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        all.retain(|_, m| now.duration_since(m.since).as_secs() < 60);
        let minute = all.entry((person, door)).or_insert(Minute { since: now, at: Vec::new(), shared: 0, told: false });
        let place = match minute.at.iter().position(|a| a.0 == from) {
            Some(place) => Some(place),
            None if minute.at.len() >= ADDRESSES => None,
            None => {
                minute.at.push((from, 0));
                Some(minute.at.len() - 1)
            }
        };
        if let Some((_, tries)) = place.map(|p| &mut minute.at[p]).filter(|a| a.1 < limit) {
            *tries += 1;
            return Room::Own;
        }
        if minute.shared >= SHARED {
            return Room::None;
        }
        minute.shared += 1;
        Room::Shared
    }

    /// Whether the log is to be told that there were too many: once a minute.
    pub fn tell(&self, door: Door, person: i64) -> bool {
        let mut all = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        all.get_mut(&(person, door)).is_some_and(|m| !std::mem::replace(&mut m.told, true))
    }

    /// No code can be checked, so no factor can be added.
    pub fn without_key() -> Service {
        Service::new(String::new(), Err(Text::verbatim("")))
    }

    /// Whether this person has a computer that is good here, or a phone code.
    pub fn works_for(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error> {
        works(conn, person, &self.name, self.phones.is_there())
    }

    /// As it stands in proofs.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Adds the key of a computer. The proof is checked first and without the
    /// database: a wrong clock or address does not use the code up.
    pub fn add_computer(&self, conn: &Mutex<Connection>, new: &NewComputer, log: &Logbook) -> Result<i64, No> {
        let guard = self.key.as_ref().ok_or(No::Unavailable)?;
        if new.name.trim() != new.name || new.name.is_empty() || new.name.chars().count() > MAX_NAME || new.name.chars().any(crate::passes::invisible) {
            return Err(No::Form("The name must be one line of 1 to 64 characters."));
        }
        if new.public_key.len() != PUBLIC_KEY_LEN {
            return Err(No::Form("The key is not a public key of ML-DSA-87."));
        }
        let locked = || conn.lock().unwrap_or_else(|e| e.into_inner());
        let (issuer, subject) = person(&locked(), new.person)?;
        let now = crate::clock::unix_now();
        let act = Act::Enrol { person: Person { issuer: &issuer, subject: &subject }, name: new.name };
        // Nothing is remembered about it: a key is added once for ever
        // (`known_key`) and takes a code with it, so a second time is no use.
        let read = ActProof::read(new.proof).map_err(|_| No::Proof)?;
        let ahead = read.signed_at(new.public_key, &act, &self.name).map_err(|_: Refusal| No::Proof)?.saturating_sub(now);
        if !(-MAX_AGE_S..=MAX_AHEAD_S).contains(&ahead) {
            return Err(No::Clock { ahead });
        }
        let key_id = read.key_id();

        let conn = locked();
        let tx = begin(&conn)?;
        if !crate::db::principal_is_active(&tx, new.person, crate::clock::now())? {
            return Err(No::Code);
        }
        // Asked before the code, which it does not use up.
        if tx.query_row("SELECT COUNT(*) > 0 FROM factors WHERE key_id = ?1", [key_id.to_string()], |r| r.get(0))? {
            return Err(No::KnownKey);
        }
        if tx.query_row("SELECT COUNT(*) >= ?2 FROM factors WHERE person = ?1 AND kind = 'computer' AND removed_at IS NULL", params![new.person, COMPUTERS], |r| r.get(0))? {
            return Err(No::TooMany);
        }
        // Gives a right: no line, no factor.
        if !log.may_give() {
            return Err(No::Log);
        }
        if !use_code(&tx, guard, &issuer, &subject, &Try { person: new.person, code: new.code, crowded: new.crowded }, now)? {
            // The try counts.
            tx.commit()?;
            return Err(No::Code);
        }
        let first: bool = tx.query_row("SELECT COUNT(*) = 0 FROM factors WHERE person = ?1", [new.person], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO factors (person, kind, name, public_key, key_id, address, made_at) VALUES (?1, 'computer', ?2, ?3, ?4, ?5, ?6)",
            params![new.person, new.name, new.public_key, key_id.to_string(), self.name, now],
        )?;
        let id = tx.last_insert_rowid();
        note(&tx, "factor.added", new.person, id, Some(if first { "first" } else { "further" }))?;
        tx.commit()?;
        Ok(id)
    }
}

/// A factor of person ?1 that works: a computer added for the address ?2, or a
/// phone code that is not switched off, while the server has their key (?3).
const WORKS: &str = "person = ?1 AND removed_at IS NULL AND off_at IS NULL AND (kind = 'computer' AND address = ?2 OR kind = 'phone' AND ?3)";

pub fn works(conn: &Connection, person: i64, address: &str, phones: bool) -> Result<bool, rusqlite::Error> {
    conn.query_row(&format!("SELECT COUNT(*) > 0 FROM factors WHERE {WORKS}"), params![person, address, phones], |r| r.get(0))
}

/// Without use for so long, a factor does not say any more that its owner is
/// still there.
const LATELY_S: i64 = 30 * 24 * 3600;

/// Whether such a factor was added or used lately (opening a part and
/// confirming count). A clock that was wrong makes this too strict or too
/// kind for a while; the next use of a factor puts it right.
pub fn in_use(conn: &Connection, person: i64, address: &str, phones: bool) -> Result<bool, rusqlite::Error> {
    conn.query_row(
        &format!("SELECT COUNT(*) > 0 FROM factors WHERE {WORKS} AND IFNULL(used_at, made_at) > ?4"),
        params![person, address, phones, crate::clock::unix_now() - LATELY_S],
        |r| r.get(0),
    )
}

/// Removes one's own factor; its public key stays, for proofs that are kept.
/// Parts that were opened with it close at their next request.
pub fn remove(conn: &Connection, person: i64, id: i64, service: &Service) -> Result<(), No> {
    let tx = begin(conn)?;
    let worked = service.works_for(&tx, person)?;
    let removed = tx.execute("UPDATE factors SET removed_at = ?3 WHERE id = ?1 AND person = ?2 AND removed_at IS NULL", params![id, person, crate::clock::unix_now()])?;
    if removed != 1 {
        return Err(No::NotFound);
    }
    // The secret of a phone is of no use any more.
    tx.execute("DELETE FROM factor_phones WHERE factor = ?1", [id])?;
    if worked && !service.works_for(&tx, person)? {
        let admin: bool = tx.query_row("SELECT COUNT(*) > 0 FROM act_people WHERE person = ?1 AND admin = 1", [person], |r| r.get(0))?;
        let (issuer, _) = self::person(&tx, person)?;
        if admin && crate::acts::accounts::remaining(&tx, &issuer, person, &|tx, id| service.in_use(tx, id))?.is_empty() {
            return Err(No::Last);
        }
    }
    note(&tx, "factor.removed", person, id, None)?;
    Ok(tx.commit()?)
}

/// Issuer and number of a person, as proofs name them.
pub fn person(conn: &Connection, id: i64) -> Result<(String, String), rusqlite::Error> {
    conn.query_row("SELECT issuer, subject FROM tokens WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
}

pub(crate) fn note(tx: &Connection, kind: &str, person: i64, num: i64, what: Option<&str>) -> Result<(), rusqlite::Error> {
    tx.execute("INSERT INTO log_notes (kind, person, num, what) VALUES (?1, ?2, ?3, ?4)", params![kind, person, num, what]).map(drop)
}

struct OpenCode {
    id: i64,
    /// Codes that were typed instead of it.
    wrong: i64,
    /// Whether what was typed is this code.
    right: bool,
}

fn open_code(conn: &Connection, key: &Key, issuer: &str, subject: &str, code: &str, now: i64) -> Result<Option<OpenCode>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, code_hash, wrong FROM factor_codes WHERE issuer = ?1 AND subject = ?2 AND used_at IS NULL AND ended_at IS NULL AND until > ?3",
        params![issuer, subject, now],
        |r| Ok(OpenCode { id: r.get(0)?, right: key.is_code(code, &r.get::<_, String>(1)?), wrong: r.get(2)? }),
    )
    .optional()
}

/// Codes made for people of another provider end; `None`: all, because
/// everybody has another number now.
pub fn end_codes_of_others(conn: &Connection, issuer: Option<&str>) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE factor_codes SET ended_at = ?2 WHERE used_at IS NULL AND ended_at IS NULL AND (?1 IS NULL OR issuer <> ?1)",
        params![issuer, crate::clock::unix_now()],
    )
    .map(drop)
}

/// Uses the person's open code up, or counts a wrong try. The caller commits
/// in both cases.
pub(crate) fn use_code(tx: &Connection, key: &Key, issuer: &str, subject: &str, new: &Try, now: i64) -> Result<bool, rusqlite::Error> {
    let (person, code) = (new.person, new.code);
    let open = open_code(tx, key, issuer, subject, code, now)?;
    if let Some(OpenCode { id, .. }) = open.as_ref().filter(|c| c.right) {
        tx.execute("UPDATE factor_codes SET used_at = ?2 WHERE id = ?1", params![id, now])?;
        return Ok(true);
    }
    if let Some(OpenCode { id, .. }) = open.filter(|c| !new.crowded || c.wrong < TRIES) {
        let wrong: i64 = tx.query_row("UPDATE factor_codes SET wrong = wrong + 1 WHERE id = ?1 RETURNING wrong", [id], |r| r.get(0))?;
        if wrong == TRIES {
            note(tx, "factor.code_tried", person, id, None)?;
        }
    }
    // Made for somebody else: it stays good for them, and who made it is told.
    // The stored form is under a key, so looking it up tells nobody anything.
    let foreign: Option<i64> = tx
        .query_row(
            "SELECT id FROM factor_codes WHERE code_hash = ?1 AND NOT (issuer = ?2 AND subject = ?3) AND used_at IS NULL AND ended_at IS NULL AND until > ?4 AND typed_by IS NOT ?5",
            params![key.of_code(code), issuer, subject, now, person],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = foreign {
        tx.execute("UPDATE factor_codes SET typed_by = ?2 WHERE id = ?1", params![id, person])?;
        note(tx, "factor.code_foreign", person, id, None)?;
    }
    Ok(false)
}

/// A proof as `act_proofs` keeps it: different for every one, and no secret.
pub fn proof_id(factor: i64, text: &str) -> String {
    format!("computer {factor}, {}", koval_provenance::hex(&koval_provenance::digest::sha384(text.as_bytes())))
}

/// One's own factors, for `GET /factors`.
pub fn list(conn: &Connection, person: i64, name: &str, phones: bool) -> Result<Vec<serde_json::Value>, rusqlite::Error> {
    let time = |s: i64| crate::clock::Timestamp::from_second(s).map(crate::clock::stored).unwrap_or_default();
    conn.prepare("SELECT id, kind, name, key_id, made_at, used_at, address, off_at IS NOT NULL FROM factors WHERE person = ?1 AND removed_at IS NULL ORDER BY id")?
        .query_map([person], |r| {
            let (kind, made_for, off): (String, String, bool) = (r.get(1)?, r.get(6)?, r.get(7)?);
            // A key signs for one address; made for another one it is of no use here.
            let works = if kind == "phone" { phones && !off } else { made_for == name };
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?, "kind": kind, "name": r.get::<_, String>(2)?, "key": r.get::<_, Option<String>>(3)?,
                "made_at": time(r.get(4)?), "used_at": r.get::<_, Option<i64>>(5)?.map(time),
                "works": works,
                // After ten wrong codes.
                "off": off,
            }))
        })?
        .collect()
}

/// What root has to know about the codes made for this person before, once.
fn trouble(tx: &Connection, issuer: &str, subject: &str) -> Result<Vec<Text>, rusqlite::Error> {
    let rows: Vec<(i64, Option<i64>)> = tx
        .prepare("SELECT wrong, typed_by FROM factor_codes WHERE issuer = ?1 AND subject = ?2 AND told = 0 ORDER BY id")?
        .query_map([issuer, subject], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    tx.execute("UPDATE factor_codes SET told = 1 WHERE issuer = ?1 AND subject = ?2", [issuer, subject])?;
    let mut said = Vec::new();
    for (wrong, typed_by) in rows {
        if wrong >= TRIES {
            said.push(text!("ATTENTION: {wrong} wrong codes were typed in the name of this person. If they did not mistype theirs, somebody else is signed in as them: ask them, and have them sign out everywhere at the identity provider.", wrong));
        }
        if let Some(account) = typed_by {
            said.push(text!("ATTENTION: an earlier code of this person was typed by account {account}. Whoever has it got it from somewhere.", account));
        }
    }
    Ok(said)
}

/// `server admin factor code --person NUMBER`: what root reads.
/// `service`: the user of the server, to whom database and key belong.
pub fn code_by_root(conn: &Connection, subject: &str, service: u32) -> Result<Vec<Text>, Text> {
    if subject.is_empty() || subject.len() > MAX_SUBJECT || subject.trim() != subject || subject.chars().any(crate::passes::invisible) {
        return Err(text!("--person needs the person's number at the identity provider: one line of at most {most} characters", most = MAX_SUBJECT));
    }
    let Some(facts) = Facts::read(conn).map_err(database)? else {
        return Err(text!("this version of the server has not run on this database yet: start it once, then ask again"));
    };
    facts.check()?;
    let tunnel = facts.tunnel();
    let key = Key::open(Path::new(&facts.key_file), &facts.key, service)?;
    let tx = begin(conn).map_err(database)?;
    let trouble = trouble(&tx, &facts.issuer, subject).map_err(database)?;
    let code = make_code_in(&tx, &key, &facts.issuer, subject, None, crate::clock::unix_now())?;
    let about = text!("A one-time code was made with which the person {subject} at {issuer} can add a computer or set up a phone code.", subject = quoted(subject), issuer = quoted(&facts.issuer));
    crate::emergency::note(&tx, "factor.code", "factor code", about).map_err(database)?;
    tx.commit().map_err(database)?;
    let mut said = trouble;
    said.extend([
        text!("One-time code for the second factor of person {subject} at {issuer}:", subject, issuer = facts.issuer),
        Text::verbatim(format!("\n    {code}\n")),
        text!("It works once, for 10 minutes, and only for this person. An earlier code of theirs has ended."),
        text!("They sign in on their own computer (koval login), then type: koval computer add. For the six digits of a phone instead: koval phone add, or the panel"),
        text!("The server's address there: {address}", address = facts.address),
        text!("Its identity, which koval must show too: {identity}", identity = facts.identity),
    ]);
    if let Some(command) = tunnel {
        said.push(text!("From another computer this needs a tunnel, open for as long as it is used: {command}", command));
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_in_proofs_is_always_a_sound_one() {
        for (settings, port, want, through) in [
            (&[][..], 8080, "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
            (&[], 80, "http://127.0.0.1", Some("ssh -L 80:127.0.0.1:80 SERVER")),
            (&[("KOVAL_PUBLIC_URL", "https://k.example/")], 8080, "https://k.example", None),
            (&[("KOVAL_PUBLIC_URL", "https://K.example")], 8080, "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
            // As deploy/setup.sh writes it: the server does not listen on 127.0.0.1.
            (&[("KOVAL_BIND", "192.168.1.5"), ("KOVAL_PUBLIC_URL", "http://192.168.1.5:8090")], 8090, "http://127.0.0.1:8090", Some("ssh -L 8090:192.168.1.5:8090 SERVER")),
            // The local end is the port that the address names.
            (&[("KOVAL_PUBLIC_URL", "http://localhost:9000")], 8080, "http://localhost:9000", Some("ssh -L 9000:127.0.0.1:8080 SERVER")),
            (&[("KOVAL_PUBLIC_URL", "http://[::1]")], 8080, "http://[::1]", Some("ssh -L 80:127.0.0.1:8080 SERVER")),
            (&[("KOVAL_PUBLIC_URL", "https://localhost.example")], 8080, "https://localhost.example", None),
            (&[("KOVAL_BIND", "::")], 8080, "http://127.0.0.1:8080", Some("ssh -L 8080:127.0.0.1:8080 SERVER")),
        ] {
            let get = |k: &str| settings.iter().find(|a| a.0 == k).map(|a| a.1.to_string());
            let facts = Facts { issuer: "i".into(), subject_at: "sub".into(), address: address(&get, port), listens: listens(&get, port), key_file: "k".into(), key: "k".into(), identity: "ABCD-EFGH-JKLM-NPQR".into() };
            assert_eq!((facts.address.as_str(), facts.tunnel().as_deref()), (want, through), "{settings:?}");
            assert!(facts.check().is_ok());
            assert!(server_is_sound(want));
        }
    }

    /// Without root a test cannot make a file of somebody else in a folder that
    /// is right, so the rule is asked by itself.
    #[test]
    fn the_key_file_belongs_to_the_server_and_to_nobody_else() {
        assert!(is_for(0o100600, 1000, 1000) && is_for(0o100400, 1000, 1000) && is_for(0o100600, 0, 0));
        // Root may own the folder, but the file of root is not the server's.
        assert!(!is_for(0o100600, 0, 1000) && !is_for(0o100600, 1001, 1000) && !is_for(0o100600, 1000, 0));
        for mode in [0o100640, 0o100620, 0o100604, 0o100602, 0o100601] {
            assert!(!is_for(mode, 1000, 1000), "{mode:o}");
        }
    }

    #[test]
    fn a_damaged_key_is_not_replaced() {
        let dir = std::env::temp_dir().join(format!("koval_factor_key_{}", uuid::Uuid::new_v4()));
        let path = dir.join("keys").join(KEY_FILE);
        let first = Key::first(&path, me()).unwrap();
        assert_eq!(Key::open(&path, &first.fingerprint(), me()).unwrap().of_code(" abcd efgh"), first.of_code("ABCD-EFGH"));
        assert_eq!(std::fs::read_dir(dir.join("keys")).unwrap().count(), 1, "nothing half-written stays");
        std::fs::write(&path, "short").unwrap();
        assert!(Key::first(&path, me()).is_err() && Key::open(&path, &first.fingerprint(), me()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"short");
        // In a folder of another user; a pipe with nobody at its other end; without an end.
        assert!(Key::read(&path, me() + 1).is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(std::process::Command::new("mkfifo").args(["-m", "600"]).arg(&path).status().unwrap().success());
        assert!(Key::read(&path, me()).is_err());
        assert!(Key::read(Path::new("/dev/zero"), 0).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
