//! Mail to the administrators. A letter is a row of `mail_outbox`, written in
//! the transaction of what it tells about; one task sends the rows. No request
//! waits for the mail server, and without its settings nothing is written.
//!
//! The connection is always encrypted and the certificate always checked:
//! TLS from the start (RFC 8314, the default) or STARTTLS, which is demanded
//! and never skipped. The password is read from its file at every sending.
//!
//! What a server answers may repeat addresses or worse, so only the step and
//! the number of the answer are kept or logged ([`Failure`]); the library's
//! error is never formatted.
//!
//! A letter can arrive twice, when the answer to a sent one is lost; both have
//! the same `Message-ID`.

use std::error::Error as _;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use koval_lang::{text, Lang, Text};
use lettre::address::Envelope;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, Certificate, CertificateStore, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use zeroize::Zeroizing;

const HOUR_S: i64 = 3600;
/// Letters that may wait at the same time; more are not taken.
const MAX_WAITING: i64 = 500;
/// So much of that room is for urgent ones alone.
const URGENT_ROOM: i64 = 100;
/// Seconds until the next try, after the first, second ... one. After the last the letter is given up.
const AGAIN_S: [i64; 6] = [60, 300, 1800, 2 * HOUR_S, 6 * HOUR_S, 14 * HOUR_S];
const LONGEST_WAIT_S: i64 = 14 * HOUR_S;
const KEEP_S: i64 = 30 * 24 * HOUR_S;
const MAX_PASSWORD: u64 = 1024;
const MAX_CA_FILE: u64 = 256 * 1024;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mail_outbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            about TEXT NOT NULL,
            message_id TEXT NOT NULL,
            recipient TEXT NOT NULL,
            subject TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('waiting', 'sent', 'failed')),
            tries INTEGER NOT NULL DEFAULT 0,
            next_at INTEGER NOT NULL,
            note TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_mail_waiting ON mail_outbox(state, next_at);
        CREATE INDEX IF NOT EXISTS idx_mail_about ON mail_outbox(about);
        CREATE TABLE IF NOT EXISTS mail_tries (at INTEGER NOT NULL);",
    )?;
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('mail_outbox') WHERE name = 'urgent'", [], |r| r.get(0))?;
    if !there {
        conn.execute("ALTER TABLE mail_outbox ADD COLUMN urgent INTEGER NOT NULL DEFAULT 0", [])?;
    }
    Ok(())
}

/// `local@domain` in plain ASCII, the only form used here (RFC 5321, 4.1.2,
/// without quoted names and address literals). Nothing in it can end a line,
/// a header or a command.
pub fn is_address(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    let atom = |a: &str| !a.is_empty() && a.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&b));
    s.len() <= 254 && local.len() <= 64 && local.split('.').all(atom) && is_host(domain)
}

fn is_host(s: &str) -> bool {
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    s.len() <= 253 && s.split('.').all(label)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// Encrypted from the first byte (port 465).
    Tls,
    /// Encrypted after the first commands (port 587), or not used at all.
    StartTls,
}

/// How long each step may take.
#[derive(Debug, Clone, Copy)]
struct Patience {
    step: Duration,
    /// From `MAIL` to the answer after the letter: long, because a letter sent
    /// twice is the price of giving up too early (RFC 5321, 4.5.3.2.6).
    send: Duration,
}

/// The settings of the mail server. No password is in here, only its file.
#[derive(Debug, Clone)]
pub struct Settings {
    host: String,
    port: u16,
    security: Security,
    login: Option<(String, PathBuf)>,
    ca_file: Option<PathBuf>,
    old_curves: koval_tls::OldCurves,
    from: String,
    to: Vec<String>,
    per_hour: i64,
    pub lang: Lang,
    patience: Patience,
}

impl Settings {
    /// The mailbox of the administrators, as root has set it.
    pub fn common(&self) -> &[String] {
        &self.to
    }

    pub fn from_env() -> Result<Option<Settings>, Text> {
        Settings::from_lookup(&|k| std::env::var(k).ok())
    }

    /// `None`: no mail server is set. A setting that is wrong or missing, and
    /// a file that cannot be used, end the start of the server.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Option<Settings>, Text> {
        let get = |k: &str| get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let wrong = |name: &str| text!("{name} has a wrong value", name);
        if get("KOVAL_SMTP_PASSWORD").is_some() {
            return Err(text!("KOVAL_SMTP_PASSWORD is not a setting: write the password into a file and name it in KOVAL_SMTP_PASSWORD_FILE"));
        }
        let Some(host) = get("KOVAL_SMTP_HOST") else {
            return match ["KOVAL_SMTP_PORT", "KOVAL_SMTP_SECURITY", "KOVAL_SMTP_USER", "KOVAL_SMTP_PASSWORD_FILE", "KOVAL_SMTP_CA_FILE", "KOVAL_SMTP_OLD_CURVES", "KOVAL_MAIL_FROM", "KOVAL_MAIL_TO"]
                .into_iter()
                .find(|k| get(k).is_some())
            {
                Some(name) => Err(text!("{name} is set, but KOVAL_SMTP_HOST is not", name)),
                None => Ok(None),
            };
        };
        let need = |name: &str| get(name).ok_or_else(|| text!("KOVAL_SMTP_HOST is set, but {name} is not", name));
        if !is_host(&host) {
            return Err(wrong("KOVAL_SMTP_HOST"));
        }
        let security = match get("KOVAL_SMTP_SECURITY").as_deref() {
            None | Some("tls") => Security::Tls,
            Some("starttls") => Security::StartTls,
            Some(_) => return Err(text!("KOVAL_SMTP_SECURITY is \"tls\" or \"starttls\"; mail without encryption is not possible")),
        };
        let port = match get("KOVAL_SMTP_PORT") {
            None if security == Security::Tls => 465,
            None => 587,
            Some(p) => p.parse().ok().filter(|p| *p != 0).ok_or_else(|| wrong("KOVAL_SMTP_PORT"))?,
        };
        let login = match (get("KOVAL_SMTP_USER"), get("KOVAL_SMTP_PASSWORD_FILE")) {
            (None, None) => None,
            (Some(user), Some(_)) if user.chars().any(char::is_control) => return Err(wrong("KOVAL_SMTP_USER")),
            (Some(user), Some(file)) => Some((user, PathBuf::from(file))),
            _ => return Err(text!("KOVAL_SMTP_USER and KOVAL_SMTP_PASSWORD_FILE belong together")),
        };
        let from = need("KOVAL_MAIL_FROM")?;
        if !is_address(&from) {
            return Err(wrong("KOVAL_MAIL_FROM"));
        }
        let mut to: Vec<String> = Vec::new();
        for address in need("KOVAL_MAIL_TO")?.split(',').map(str::trim) {
            if !is_address(address) {
                return Err(wrong("KOVAL_MAIL_TO"));
            }
            if !to.iter().any(|t| t == address) {
                to.push(address.to_string());
            }
        }
        let per_hour = match get("KOVAL_MAIL_PER_HOUR") {
            None => 20,
            Some(n) => n.parse().ok().filter(|n| (1..=1000).contains(n)).ok_or_else(|| wrong("KOVAL_MAIL_PER_HOUR"))?,
        };
        let lang = match get("KOVAL_MAIL_LANG") {
            None => Lang::ENGLISH,
            Some(l) => Lang::find(&l)
                .filter(|l| *l == Lang::ENGLISH || crate::LANGUAGES.files().iter().any(|(code, _)| *code == l.code()))
                .ok_or_else(|| wrong("KOVAL_MAIL_LANG"))?,
        };
        let old_curves = match get("KOVAL_SMTP_OLD_CURVES").as_deref() {
            None | Some("0") => koval_tls::OldCurves::Refused,
            Some("1") => koval_tls::OldCurves::Last,
            Some(_) => return Err(wrong("KOVAL_SMTP_OLD_CURVES")),
        };
        let settings = Settings {
            host,
            port,
            security,
            login,
            ca_file: get("KOVAL_SMTP_CA_FILE").map(PathBuf::from),
            old_curves,
            from,
            to,
            per_hour,
            lang,
            patience: Patience { step: Duration::from_secs(30), send: Duration::from_secs(600) },
        };
        // Files that cannot be used are found now, not with the first letter.
        if let Some((_, file)) = &settings.login {
            read_password(file)?;
        }
        settings.encryption()?;
        Ok(Some(settings))
    }

    /// Checks the certificate against Mozilla's list, or against the operator's own file alone.
    fn encryption(&self) -> Result<TlsParameters, Text> {
        koval_tls::install(self.old_curves);
        let builder = TlsParameters::builder(self.host.clone());
        let builder = match &self.ca_file {
            None => builder.certificate_store(CertificateStore::WebpkiRoots),
            Some(file) => {
                let bad = || text!("KOVAL_SMTP_CA_FILE: no certificate can be read from {file}", file = file.display());
                let pem = read_small(file, MAX_CA_FILE).map_err(|_| bad())?;
                // An empty list would be accepted here and then trust nobody.
                if !pem.windows(27).any(|w| w == b"-----BEGIN CERTIFICATE-----") {
                    return Err(bad());
                }
                let own = Certificate::from_pem(&pem).map_err(|_| bad())?;
                builder.certificate_store(CertificateStore::None).add_root_certificate(own)
            }
        };
        builder.build().map_err(|_| text!("the encryption for the mail server cannot be set up"))
    }
}

/// A regular file of at most `max` bytes.
fn read_small(path: &Path, max: u64) -> std::io::Result<Zeroizing<Vec<u8>>> {
    use std::io::Read as _;
    // Looked at before it is opened: opening a pipe would wait for its writer.
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(max.min(4096) as usize + 1));
    std::fs::File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn read_password(path: &Path) -> Result<Zeroizing<String>, Text> {
    let file = path.display();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(path).map_err(|e| text!("KOVAL_SMTP_PASSWORD_FILE: {file}: {why}", file, why = koval_lang::io(&e)))?.permissions().mode();
        if mode & 0o027 != 0 {
            return Err(text!("KOVAL_SMTP_PASSWORD_FILE: {file} can be read by everybody or written by its group; set its mode to 0640 or 0600", file));
        }
    }
    let bytes = read_small(path, MAX_PASSWORD).map_err(|e| text!("KOVAL_SMTP_PASSWORD_FILE: {file}: {why}", file, why = koval_lang::io(&e)))?;
    let text = std::str::from_utf8(&bytes).unwrap_or("");
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(text!("KOVAL_SMTP_PASSWORD_FILE: {file} does not hold one line with the password", file));
    }
    Ok(Zeroizing::new(text.to_string()))
}

/// What a letter says. Neither part may hold a stranger's text in `subject`.
#[derive(Debug, Clone)]
pub struct Letter {
    pub subject: String,
    pub body: String,
}

/// The settings and the bell of the sending task.
pub struct Mailer {
    settings: Settings,
    bell: tokio::sync::Notify,
}

impl Mailer {
    pub fn new(settings: Settings) -> Mailer {
        Mailer { settings, bell: tokio::sync::Notify::new() }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Something was stored: call it after the commit.
    pub fn wake(&self) {
        self.bell.notify_one();
    }

    /// Sends what is due, for ever. The database is free while it talks to the mail server.
    pub async fn run(self: Arc<Mailer>, conn: Arc<Mutex<Connection>>) {
        loop {
            let pause = match self.step(&conn, crate::clock::unix_now()).await {
                Ok(Step::Tried) => continue,
                Ok(Step::Wait(seconds)) => seconds.clamp(1, HOUR_S) as u64,
                Err(e) => {
                    tracing::error!("mail: the queue cannot be read: {e}");
                    60
                }
            };
            tokio::time::timeout(Duration::from_secs(pause), self.bell.notified()).await.ok();
        }
    }

    /// At most one letter.
    async fn step(&self, conn: &Mutex<Connection>, now: i64) -> Result<Step, rusqlite::Error> {
        let next = take(&conn.lock().unwrap_or_else(|e| e.into_inner()), self.settings.per_hour, now)?;
        let due = match next {
            Next::Wait(s) => return Ok(Step::Wait(s)),
            Next::Letter(due) => due,
        };
        let result = send(&self.settings, &due).await;
        match &result {
            Ok(()) => tracing::info!("mail {}: sent", due.id),
            Err(f) => tracing::warn!("mail {}: not sent at try {}: {}", due.id, due.tries, f.code()),
        }
        finish(&conn.lock().unwrap_or_else(|e| e.into_inner()), &due, result)?;
        Ok(Step::Tried)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Tried,
    /// Nothing can be sent for so many seconds.
    Wait(i64),
}

/// Stores a letter for each address, in the caller's transaction. `about` names
/// what it tells about, for [`state_of`]. `urgent`: it goes before the others,
/// and has room of its own in the queue and within the hour. False: there is no
/// room now, and nothing was stored.
pub fn enqueue(conn: &Connection, to: &[String], about: &str, letter: &Letter, urgent: bool, now: i64) -> Result<bool, rusqlite::Error> {
    conn.execute("DELETE FROM mail_outbox WHERE state != 'waiting' AND created_at < ?1 - ?2", [now, KEEP_S])?;
    let waiting: i64 = conn.query_row("SELECT COUNT(*) FROM mail_outbox WHERE state = 'waiting'", [], |r| r.get(0))?;
    if waiting + to.len() as i64 > MAX_WAITING - if urgent { 0 } else { URGENT_ROOM } {
        // Whoever wants to store it tries again every few seconds.
        static SAID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        if (now - SAID.load(std::sync::atomic::Ordering::Relaxed)).abs() >= HOUR_S {
            SAID.store(now, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!("mail: {waiting} letters are waiting, new ones are not taken");
        }
        return Ok(false);
    }
    for to in to {
        conn.execute(
            "INSERT INTO mail_outbox (about, message_id, recipient, subject, body, created_at, state, next_at, urgent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'waiting', ?6, ?7)",
            params![about, uuid::Uuid::new_v4().simple().to_string(), to, letter.subject, letter.body, now, urgent],
        )?;
    }
    Ok(true)
}

/// `waiting` or `failed` when one of the letters is, else `sent`; `None`: there is no letter.
pub fn state_of(conn: &Connection, about: &str) -> Result<Option<&'static str>, rusqlite::Error> {
    let worst: Option<i64> = conn.query_row(
        "SELECT MAX(CASE state WHEN 'failed' THEN 2 WHEN 'waiting' THEN 1 ELSE 0 END) FROM mail_outbox WHERE about = ?1",
        [about],
        |r| r.get(0),
    )?;
    Ok(worst.map(|w| ["sent", "waiting", "failed"][w.clamp(0, 2) as usize]))
}

/// Why the newest letter that did not go out has not, for the administrators' page.
pub fn last_trouble(conn: &Connection) -> Result<Option<Text>, rusqlite::Error> {
    let note: Option<String> = conn
        .query_row("SELECT note FROM mail_outbox WHERE note IS NOT NULL AND state != 'sent' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .optional()?;
    Ok(note.map(|n| explain(&n)))
}

/// Words of strangers for a letter, and for everything else that tells of them:
/// the one cleaner. One line of at most `max` characters, without what hides or
/// turns its neighbours, and without what a mail program makes a link of: an
/// address needs `://`, `@`, or a dot before a letter.
pub fn plain_words(raw: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in raw.chars() {
        let c = match c {
            c if c.is_whitespace() => ' ',
            c if c.is_control() || crate::passes::invisible(c) || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{10ffff}') => continue,
            '"' => '\'',
            '@' | '<' | '>' | '\\' => ' ',
            // Other signs that are taken for a dot, a slash or a colon.
            '\u{2024}' | '\u{3002}' | '\u{fe52}' | '\u{ff0e}' | '\u{ff61}' | '\u{2044}' | '\u{2215}' | '\u{ff0f}' | '\u{ff1a}' | '\u{fe55}' | '\u{ff20}' => ' ',
            c => c,
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        let blank = c.is_alphabetic() && out.ends_with('.') || c == '/' && out.ends_with(':');
        for c in blank.then_some(' ').into_iter().chain([c]) {
            if count == max {
                return koval_lang::plain::contained(&format!("{}…", out.trim_end()));
            }
            out.push(c);
            count += 1;
        }
    }
    koval_lang::plain::contained(out.trim_end())
}

/// The same in quotation marks, which nothing inside can end.
pub fn quoted_words(raw: &str, max: usize) -> String {
    format!("\"{}\"", plain_words(raw, max))
}

struct Due {
    id: i64,
    message_id: String,
    recipient: String,
    subject: String,
    body: String,
    created_at: i64,
    tries: i64,
}

enum Next {
    Letter(Due),
    Wait(i64),
}

/// Takes the next letter and counts the try before anything is sent, so that
/// neither a crash nor a restart gives more tries than the limit.
fn take(conn: &Connection, per_hour: i64, now: i64) -> Result<Next, rusqlite::Error> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // Times from the future are left over from a clock that was wrong.
    tx.execute("DELETE FROM mail_tries WHERE at <= ?1 - ?2 OR at > ?1 + ?2", [now, HOUR_S])?;
    tx.execute("UPDATE mail_outbox SET next_at = ?1 WHERE state = 'waiting' AND next_at > ?1 + ?2", [now, LONGEST_WAIT_S])?;
    let (tried, oldest): (i64, Option<i64>) = tx.query_row("SELECT COUNT(*), MIN(at) FROM mail_tries", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    // Of those that are due the urgent ones first.
    let next: Option<(i64, i64, bool)> = tx
        .query_row("SELECT id, next_at, urgent FROM mail_outbox WHERE state = 'waiting' ORDER BY next_at <= ?1 DESC, CASE WHEN next_at <= ?1 THEN urgent END DESC, next_at, id LIMIT 1", [now], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let wait = match next {
        None => HOUR_S,
        Some((_, at, _)) if at > now => at - now,
        // Urgent letters have as much room again.
        Some((_, _, urgent)) if tried >= if urgent { 2 * per_hour } else { per_hour } => {
            let again: Option<i64> = tx.query_row("SELECT MIN(next_at) FROM mail_outbox WHERE state = 'waiting' AND urgent = 1 AND next_at > ?1", [now], |r| r.get(0))?;
            (oldest.unwrap_or(now) + HOUR_S).min(again.unwrap_or(i64::MAX)) - now
        }
        Some((id, ..)) => {
            tx.execute("INSERT INTO mail_tries (at) VALUES (?1)", [now])?;
            let due = tx.query_row(
                "UPDATE mail_outbox SET tries = tries + 1 WHERE id = ?1
                 RETURNING id, message_id, recipient, subject, body, created_at, tries",
                [id],
                |r| {
                    Ok(Due {
                        id: r.get(0)?,
                        message_id: r.get(1)?,
                        recipient: r.get(2)?,
                        subject: r.get(3)?,
                        body: r.get(4)?,
                        created_at: r.get(5)?,
                        tries: r.get(6)?,
                    })
                },
            )?;
            // The next try is set before this one, for a crash in between.
            match AGAIN_S.get(due.tries as usize - 1) {
                Some(s) => tx.execute("UPDATE mail_outbox SET next_at = ?2 WHERE id = ?1", [id, now + s])?,
                None => close(&tx, id, "failed", "crashed")?,
            };
            tx.commit()?;
            return Ok(Next::Letter(due));
        }
    };
    tx.commit()?;
    Ok(Next::Wait(wait))
}

/// A letter that nobody is to get any more.
pub fn give_up(conn: &Connection, id: i64) -> Result<(), rusqlite::Error> {
    close(conn, id, "failed", "").map(drop)
}

/// The letter ends, and with it what it said and to whom.
fn close(conn: &Connection, id: i64, state: &str, note: &str) -> Result<usize, rusqlite::Error> {
    conn.execute("UPDATE mail_outbox SET state = ?2, note = NULLIF(?3, ''), recipient = '', subject = '', body = '' WHERE id = ?1", params![id, state, note])
}

fn finish(conn: &Connection, due: &Due, result: Result<(), Failure>) -> Result<(), rusqlite::Error> {
    match result {
        Ok(()) => close(conn, due.id, "sent", "")?,
        Err(f) if due.tries as usize > AGAIN_S.len() => close(conn, due.id, "failed", &f.code())?,
        Err(f) => conn.execute("UPDATE mail_outbox SET note = ?2 WHERE id = ?1", params![due.id, f.code()])?,
    };
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Settings,
    Connect,
    Encrypt,
    Login,
    Send,
}

/// Where a sending stopped, and the number of the server's answer if there was
/// one. Nothing else is known here, so nothing else can get into a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failure {
    at: At,
    why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    Answer(u16),
    Timeout,
    /// The certificate or the encryption was refused.
    Tls,
    /// The server knows no key exchange that KOVAL accepts.
    NoCommon,
    /// The server does not offer what is needed (STARTTLS, a way to log in).
    NotOffered,
    Broken,
}

impl Failure {
    /// The form for the log and the database: `login 535`.
    fn code(self) -> String {
        let at = match self.at {
            At::Settings => "settings",
            At::Connect => "connect",
            At::Encrypt => "encrypt",
            At::Login => "login",
            At::Send => "send",
        };
        match self.why {
            Why::Answer(n) => format!("{at} {n}"),
            Why::Timeout => format!("{at} timeout"),
            Why::Tls => format!("{at} tls"),
            Why::NoCommon => format!("{at} no-common"),
            Why::NotOffered => format!("{at} not-offered"),
            Why::Broken => format!("{at} broken"),
        }
    }

    fn of(at: At, e: &lettre::transport::smtp::Error) -> Failure {
        let why = if koval_tls::nothing_in_common(e) {
            Why::NoCommon
        } else if let Some(code) = e.status() {
            Why::Answer(code.into())
        } else if e.is_client() {
            Why::NotOffered
        } else {
            // rustls reports a refused certificate as an I/O error of the kind InvalidData.
            let mut source = e.source();
            let mut kind = None;
            while let (Some(s), None) = (source, kind) {
                kind = s.downcast_ref::<std::io::Error>().map(std::io::Error::kind);
                source = s.source();
            }
            match kind {
                Some(std::io::ErrorKind::InvalidData) => Why::Tls,
                Some(std::io::ErrorKind::TimedOut) => Why::Timeout,
                _ if e.is_tls() => Why::Tls,
                _ => Why::Broken,
            }
        };
        Failure { at, why }
    }
}

/// A stored code as a sentence.
fn explain(code: &str) -> Text {
    let (at, why) = code.split_once(' ').unwrap_or((code, ""));
    let why = match why {
        "timeout" => text!("the mail server did not answer in time"),
        "tls" => text!("the certificate of the mail server was refused"),
        "no-common" => text!("the mail server accepts nothing KOVAL offers; usually it knows only X25519 or P-256, and KOVAL_SMTP_OLD_CURVES=1 allows them"),
        "not-offered" => text!("the mail server does not offer it"),
        "" | "broken" => text!("the connection broke or could not be made"),
        number => text!("the mail server answered {number}", number),
    };
    match at {
        "settings" => text!("The password file or the certificate file of the mail server cannot be used."),
        "connect" => text!("Mail stopped at connecting: {why}.", why),
        "encrypt" => text!("Mail stopped at starting encryption: {why}.", why),
        "login" => text!("Mail stopped at logging in: {why}.", why),
        "send" => text!("Mail stopped at sending: {why}.", why),
        _ => text!("The server stopped while it was sending."),
    }
}

/// One step with its time limit. The library itself limits only the connecting.
async fn within<T>(at: At, limit: Duration, f: impl Future<Output = Result<T, lettre::transport::smtp::Error>>) -> Result<T, Failure> {
    match tokio::time::timeout(limit, f).await {
        Err(_) => Err(Failure { at, why: Why::Timeout }),
        Ok(r) => r.map_err(|e| Failure::of(at, &e)),
    }
}

async fn send(s: &Settings, due: &Due) -> Result<(), Failure> {
    let unusable = Failure { at: At::Settings, why: Why::Broken };
    let tls = s.encryption().map_err(|_| unusable)?;
    let login = match &s.login {
        None => None,
        Some((user, file)) => {
            let password = read_password(file).map_err(|_| unusable)?;
            Some(Credentials::new(user.clone(), password.to_string()))
        }
    };
    let from = s.from.parse().map_err(|_| unusable)?;
    let to = due.recipient.parse().map_err(|_| unusable)?;
    let envelope = Envelope::new(Some(from), vec![to]).map_err(|_| unusable)?;

    let hello = ClientId::default();
    let (first, later) = match s.security {
        Security::Tls => (Some(tls), None),
        Security::StartTls => (None, Some(tls)),
    };
    let limit = s.patience.step;
    let mut c = within(At::Connect, limit, AsyncSmtpConnection::connect_tokio1((s.host.as_str(), s.port), Some(limit), &hello, first, None)).await?;
    if let Some(tls) = later {
        within(At::Encrypt, limit, c.starttls(tls, &hello)).await?;
    }
    // Whatever the library did: no word more over an open line.
    if !c.is_encrypted() {
        return Err(Failure { at: At::Encrypt, why: Why::NotOffered });
    }
    if let Some(login) = login {
        within(At::Login, limit, c.auth(&[Mechanism::Plain, Mechanism::Login], &login)).await?;
    }
    within(At::Send, s.patience.send, c.send(&envelope, message(s, due).as_bytes())).await?;
    // The letter is accepted; how the server says goodbye does not matter.
    within(At::Send, limit, c.quit()).await.ok();
    Ok(())
}

/// The letter as RFC 5322 wants it, in ASCII with short lines (the body in
/// base64), so that no line of it can be a header, a command or its end.
fn message(s: &Settings, due: &Due) -> String {
    let domain = s.from.split_once('@').map_or("", |(_, d)| d);
    let mut out = format!(
        "Date: {}\r\nFrom: KOVAL <{}>\r\nTo: <{}>\r\nMessage-ID: <{}@{domain}>\r\nSubject: {}\r\n\
         Auto-Submitted: auto-generated\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        date(due.created_at),
        s.from,
        due.recipient,
        due.message_id,
        header(&due.subject),
    );
    // Text in base64 has CRLF at the line ends (RFC 2046, 4.1.1).
    let body = STANDARD.encode(due.body.replace("\r\n", "\n").replace('\n', "\r\n"));
    for line in body.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(line).unwrap_or(""));
        out.push_str("\r\n");
    }
    out
}

/// A header text as encoded words of at most 75 characters (RFC 2047, 2).
fn header(text: &str) -> String {
    let mut words = vec![String::new()];
    for c in text.chars().filter(|c| !c.is_control()) {
        if words.last().is_some_and(|w| w.len() + c.len_utf8() > 45) {
            words.push(String::new());
        }
        if let Some(w) = words.last_mut() {
            w.push(c);
        }
    }
    words.iter().map(|w| format!("=?utf-8?B?{}?=", STANDARD.encode(w))).collect::<Vec<_>>().join("\r\n ")
}

/// RFC 5322, 3.3: `Fri, 25 Dec 2026 04:07:51 +0000`.
fn date(at: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let t = crate::clock::stored(crate::clock::Timestamp::from_second(at).unwrap_or_default());
    let month: usize = t[5..7].parse().unwrap_or(1);
    format!("{}, {} {} {} {} +0000", DAYS[at.div_euclid(86_400).rem_euclid(7) as usize], &t[8..10], MONTHS[month - 1], &t[..4], &t[11..19])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;
    use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
    use tokio_rustls::rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::TlsAcceptor;

    const NOW: i64 = 1_782_000_000;
    const PASSWORD: &str = "pass-Zażółć 42";
    const USER: &str = "koval-login";

    /// Certificates for `localhost`, made anew for each run: P-384, a CA and two leaves.
    struct Pki(PathBuf);

    impl Pki {
        fn get() -> &'static Pki {
            static PKI: OnceLock<Pki> = OnceLock::new();
            PKI.get_or_init(|| {
                let dir = std::env::temp_dir().join(format!("koval_mail_{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&dir).unwrap();
                let script = r#"set -eu
key() { openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-384 -out "$1.key"; }
for ca in ca other; do
  key $ca
  openssl req -x509 -new -key $ca.key -sha384 -days 30 -subj "/CN=test $ca" -out $ca.pem
done
for leaf in localhost elsewhere.example; do
  key $leaf
  openssl req -new -key $leaf.key -subj "/CN=$leaf" -out $leaf.csr
  printf 'basicConstraints=CA:FALSE\nsubjectAltName=DNS:%s\n' $leaf > $leaf.ext
  openssl x509 -req -in $leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -sha384 -days 30 -extfile $leaf.ext -out $leaf.pem
done"#;
                let out = std::process::Command::new("sh").args(["-c", script]).current_dir(&dir).output().unwrap();
                assert!(out.status.success(), "openssl is needed: {}", String::from_utf8_lossy(&out.stderr));
                Pki(dir)
            })
        }

        fn acceptor(&self, name: &str) -> TlsAcceptor {
            let cert = CertificateDer::from_pem_file(self.0.join(format!("{name}.pem"))).unwrap();
            let key = PrivateKeyDer::from_pem_file(self.0.join(format!("{name}.key"))).unwrap();
            koval_tls::install(koval_tls::OldCurves::Refused);
            let provider = tokio_rustls::rustls::crypto::CryptoProvider::get_default().unwrap().clone();
            let config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert], key).unwrap();
            TlsAcceptor::from(Arc::new(config))
        }
    }

    /// What the stand-in server does instead of its work.
    #[derive(Clone, Copy, PartialEq)]
    enum Mood {
        Good,
        WrongName,
        NoStartTls,
        Silent,
        SilentAfterLetter,
        RefusesLogin,
        RefusesRecipient,
        HangsUpAfterLetter,
        OnlyLoginMechanism,
        /// A quarter of a second for each answer.
        Slow,
        HangsUpAtOnce,
        HangsUpInLetter,
    }

    /// Lines the server got, `tls:` before those that came encrypted.
    type Seen = Arc<Mutex<Vec<String>>>;

    struct Fake {
        port: u16,
        seen: Seen,
    }

    impl Fake {
        async fn start(security: Security, mood: Mood) -> Fake {
            let acceptor = Pki::get().acceptor(if mood == Mood::WrongName { "elsewhere.example" } else { "localhost" });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let seen = Seen::default();
            let log = seen.clone();
            tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let (acceptor, log) = (acceptor.clone(), log.clone());
                    tokio::spawn(async move {
                        if security == Security::Tls {
                            if let Ok(tls) = acceptor.accept(tcp).await {
                                talk(&mut BufReader::new(tls), &log, mood, true, true).await;
                            }
                            return;
                        }
                        let mut plain = BufReader::new(tcp);
                        if talk(&mut plain, &log, mood, false, true).await {
                            if let Ok(tls) = acceptor.accept(plain.into_inner()).await {
                                talk(&mut BufReader::new(tls), &log, mood, true, false).await;
                            }
                        }
                    });
                }
            });
            Fake { port, seen }
        }

        fn lines(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }

        /// The letters, as they came, decoded.
        fn letters(&self) -> Vec<(String, String)> {
            let all = self.lines();
            let mut out = Vec::new();
            for part in all.split(|l| l == "tls:DATA").skip(1) {
                let raw: Vec<&str> = part.iter().take_while(|l| *l != "tls:.").map(|l| l.strip_prefix("tls:").unwrap()).collect();
                let blank = raw.iter().position(|l| l.is_empty()).unwrap();
                let body = STANDARD.decode(raw[blank + 1..].concat()).unwrap();
                out.push((raw[..blank].join("\n"), String::from_utf8(body).unwrap()));
            }
            out
        }
    }

    async fn line<S: AsyncBufRead + Unpin>(s: &mut S) -> Option<String> {
        let mut l = String::new();
        match s.read_line(&mut l).await {
            Ok(n) if n > 0 => Some(l.trim_end_matches(['\r', '\n']).to_string()),
            _ => None,
        }
    }

    /// One conversation; `true` when the client may start encryption now.
    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(s: &mut BufReader<S>, seen: &Seen, mood: Mood, tls: bool, greet: bool) -> bool {
        if mood == Mood::Silent {
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
        if mood == Mood::HangsUpAtOnce {
            return false;
        }
        if greet && s.write_all(b"220 localhost ready\r\n").await.is_err() {
            return false;
        }
        let mut in_letter = false;
        while let Some(l) = line(s).await {
            seen.lock().unwrap().push(format!("{}{l}", if tls { "tls:" } else { "" }));
            let word = l.split(' ').next().unwrap_or("").to_ascii_uppercase();
            let answer = if in_letter {
                if mood == Mood::HangsUpInLetter {
                    return false;
                }
                if l != "." {
                    continue;
                }
                in_letter = false;
                match mood {
                    Mood::SilentAfterLetter => {
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                        String::new()
                    }
                    Mood::HangsUpAfterLetter => {
                        s.write_all(b"250 taken\r\n").await.ok();
                        return false;
                    }
                    _ => "250 taken".to_string(),
                }
            } else {
                match word.as_str() {
                    "EHLO" if tls && mood == Mood::OnlyLoginMechanism => "250-localhost\r\n250 AUTH LOGIN".into(),
                    "EHLO" if tls => "250-localhost\r\n250-8BITMIME\r\n250 AUTH PLAIN LOGIN".into(),
                    "EHLO" if mood == Mood::NoStartTls => "250-localhost\r\n250 AUTH PLAIN LOGIN".into(),
                    "EHLO" => "250-localhost\r\n250-AUTH PLAIN LOGIN\r\n250 STARTTLS".into(),
                    "STARTTLS" => {
                        s.write_all(b"220 go on\r\n").await.ok();
                        return true;
                    }
                    "AUTH" if mood == Mood::RefusesLogin => format!("535 no: {l} {USER} {PASSWORD} admin@example.org"),
                    "AUTH" if l.starts_with("AUTH LOGIN") => {
                        for prompt in ["334 VXNlcm5hbWU6\r\n", "334 UGFzc3dvcmQ6\r\n"] {
                            s.write_all(prompt.as_bytes()).await.ok();
                            let Some(a) = line(s).await else { return false };
                            let plain = String::from_utf8(STANDARD.decode(a).unwrap()).unwrap();
                            seen.lock().unwrap().push(format!("login:{plain}"));
                        }
                        "235 welcome".into()
                    }
                    "AUTH" => "235 welcome".into(),
                    "RCPT" if mood == Mood::RefusesRecipient => format!("550 {l} is unknown here"),
                    "DATA" => {
                        in_letter = true;
                        "354 go on".into()
                    }
                    "QUIT" => "221 bye".into(),
                    _ => "250 good".into(),
                }
            };
            if mood == Mood::Slow {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            if s.write_all(format!("{answer}\r\n").as_bytes()).await.is_err() {
                return false;
            }
        }
        false
    }

    fn password_file(content: &str, mode: u32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let p = std::env::temp_dir().join(format!("koval_mail_pw_{}", uuid::Uuid::new_v4()));
        std::fs::write(&p, content).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    /// Two administrators; `password` switches the login on.
    fn settings(host: &str, port: u16, security: &str, password: Option<&Path>) -> Settings {
        read(&[
            ("KOVAL_SMTP_HOST", host),
            ("KOVAL_SMTP_PORT", &port.to_string()),
            ("KOVAL_SMTP_SECURITY", security),
            ("KOVAL_SMTP_USER", if password.is_some() { USER } else { "" }),
            ("KOVAL_SMTP_PASSWORD_FILE", password.and_then(Path::to_str).unwrap_or("")),
            ("KOVAL_MAIL_FROM", "koval@example.org"),
            ("KOVAL_MAIL_TO", "admin@example.org, second@example.org"),
        ])
        .unwrap()
        .unwrap()
    }

    fn read(vars: &[(&str, &str)]) -> Result<Option<Settings>, Text> {
        Settings::from_lookup(&|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()))
    }

    fn mailer(fake: &Fake, security: Security) -> Mailer {
        let file = password_file(&format!("{PASSWORD}\n"), 0o600);
        let mut s = settings("localhost", fake.port, if security == Security::Tls { "tls" } else { "starttls" }, Some(&file));
        s.ca_file = Some(Pki::get().0.join("ca.pem"));
        s.to.truncate(1);
        s.patience = Patience { step: Duration::from_secs(5), send: Duration::from_secs(5) };
        Mailer::new(s)
    }

    fn db() -> Mutex<Connection> {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        Mutex::new(c)
    }

    fn put(c: &Mutex<Connection>, m: &Mailer, about: &str) {
        let l = Letter { subject: "KOVAL: prośba o dostęp".into(), body: "Pierwsza linia: żółw\n.\nQUIT\n".into() };
        enqueue(&c.lock().unwrap(), &m.settings.to, about, &l, false, NOW).unwrap();
    }

    fn row(c: &Mutex<Connection>) -> (String, i64, Option<String>, String) {
        c.lock().unwrap().query_row("SELECT state, tries, note, recipient || subject || body FROM mail_outbox ORDER BY id LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
    }

    /// One try against a server in this mood: the note that is left, and the server.
    async fn try_once(security: Security, mood: Mood, change: impl Fn(&mut Settings)) -> (String, Option<String>, Fake) {
        let fake = Fake::start(security, mood).await;
        let mut m = mailer(&fake, security);
        change(&mut m.settings);
        let c = db();
        put(&c, &m, "x");
        assert_eq!(m.step(&c, NOW).await.unwrap(), Step::Tried);
        let (state, _, note, _) = row(&c);
        (state, note, fake)
    }

    fn plain_login() -> String {
        format!("tls:AUTH PLAIN {}", STANDARD.encode(format!("\0{USER}\0{PASSWORD}")))
    }

    #[tokio::test]
    async fn a_letter_arrives_over_both_kinds_of_encryption() {
        for security in [Security::Tls, Security::StartTls] {
            let fake = Fake::start(security, Mood::Good).await;
            let m = mailer(&fake, security);
            let c = db();
            put(&c, &m, "x");
            assert_eq!(state_of(&c.lock().unwrap(), "x").unwrap(), Some("waiting"));
            assert_eq!(m.step(&c, NOW).await.unwrap(), Step::Tried);
            assert_eq!(row(&c), ("sent".into(), 1, None, String::new()), "nothing of the letter stays");
            assert_eq!(state_of(&c.lock().unwrap(), "x").unwrap(), Some("sent"));
            assert_eq!(m.step(&c, NOW).await.unwrap(), Step::Wait(HOUR_S), "sent once");

            let lines = fake.lines();
            assert!(lines.contains(&plain_login()), "{lines:?}");
            assert!(lines.contains(&"tls:MAIL FROM:<koval@example.org>".to_string()), "{lines:?}");
            assert!(lines.contains(&"tls:RCPT TO:<admin@example.org>".to_string()), "{lines:?}");
            let open: Vec<_> = lines.iter().filter(|l| !l.starts_with("tls:")).map(|l| l.split(' ').next().unwrap()).collect();
            assert_eq!(open, if security == Security::Tls { vec![] } else { vec!["EHLO", "STARTTLS"] });
            let (head, body) = &fake.letters()[0];
            assert_eq!(body, "Pierwsza linia: żółw\r\n.\r\nQUIT\r\n");
            for h in ["Date: Sun, 21 Jun 2026 00:00:00 +0000", "From: KOVAL <koval@example.org>", "To: <admin@example.org>", "Auto-Submitted: auto-generated", "Content-Type: text/plain; charset=utf-8"] {
                assert!(head.lines().any(|l| l == h), "{h}: {head}");
            }
            assert!(head.is_ascii());
        }
    }

    #[tokio::test]
    async fn the_old_way_to_log_in_works_too() {
        let (state, _, fake) = try_once(Security::Tls, Mood::OnlyLoginMechanism, |_| ()).await;
        assert_eq!(state, "sent");
        assert!(fake.lines().contains(&format!("login:{PASSWORD}")) && fake.lines().contains(&format!("login:{USER}")));
    }

    #[tokio::test]
    async fn a_certificate_that_is_not_right_gets_neither_password_nor_letter() {
        let other = |s: &mut Settings| s.ca_file = Some(Pki::get().0.join("other.pem"));
        let mozilla = |s: &mut Settings| s.ca_file = None;
        for (security, at) in [(Security::Tls, "connect tls"), (Security::StartTls, "encrypt tls")] {
            for (what, got) in [
                ("wrong name", try_once(security, Mood::WrongName, |_| ()).await),
                ("unknown authority", try_once(security, Mood::Good, other).await),
                ("not on Mozilla's list", try_once(security, Mood::Good, mozilla).await),
            ] {
                let (state, note, fake) = got;
                assert_eq!((state.as_str(), note.as_deref()), ("waiting", Some(at)), "{what}");
                assert!(fake.lines().iter().all(|l| l.starts_with("EHLO") || l == "STARTTLS"), "{what}: {:?}", fake.lines());
            }
        }
    }

    #[tokio::test]
    async fn without_starttls_nothing_is_said() {
        let (state, note, fake) = try_once(Security::StartTls, Mood::NoStartTls, |_| ()).await;
        assert_eq!((state.as_str(), note.as_deref()), ("waiting", Some("encrypt not-offered")));
        let lines = fake.lines();
        assert!(lines.iter().all(|l| l.starts_with("EHLO") || l == "QUIT"), "{lines:?}");
    }

    #[tokio::test]
    async fn an_answer_that_repeats_secrets_is_kept_as_its_number() {
        let (_, note, _) = try_once(Security::Tls, Mood::RefusesLogin, |_| ()).await;
        assert_eq!(note.as_deref(), Some("login 535"));
        let (_, note, _) = try_once(Security::Tls, Mood::RefusesRecipient, |_| ()).await;
        assert_eq!(note.as_deref(), Some("send 550"));
        // Also not in what a programmer would print.
        let file = password_file(PASSWORD, 0o600);
        let shown = format!("{:?}", settings("mail.example.org", 465, "tls", Some(&file)));
        assert!(!shown.contains(PASSWORD));
    }

    #[tokio::test]
    async fn a_silent_server_costs_only_time_and_a_lost_goodbye_nothing() {
        let quick = |s: &mut Settings| s.patience = Patience { step: Duration::from_millis(300), send: Duration::from_millis(300) };
        let (state, note, _) = try_once(Security::StartTls, Mood::Silent, quick).await;
        assert_eq!((state.as_str(), note.as_deref()), ("waiting", Some("connect timeout")));
        let slow_step = |s: &mut Settings| s.patience.send = Duration::from_millis(500);
        let (state, note, _) = try_once(Security::Tls, Mood::SilentAfterLetter, slow_step).await;
        assert_eq!((state.as_str(), note.as_deref()), ("waiting", Some("send timeout")));
        let (state, note, fake) = try_once(Security::Tls, Mood::HangsUpAfterLetter, |_| ()).await;
        assert_eq!((state.as_str(), note), ("sent", None));
        assert_eq!(fake.letters().len(), 1);
    }

    #[tokio::test]
    async fn the_database_is_free_while_the_server_is_silent() {
        let fake = Fake::start(Security::Tls, Mood::SilentAfterLetter).await;
        let m = Arc::new(mailer(&fake, Security::Tls));
        let c = Arc::new(db());
        put(&c, &m, "x");
        let task = tokio::spawn(m.clone().run(c.clone()));
        while fake.lines().last().map(String::as_str) != Some("tls:.") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(c.try_lock().is_ok(), "a request could not go on");
        task.abort();
    }

    /// Whatever the mail server does, notices are handed out and requests are
    /// answered meanwhile, and no letter is lost.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_bad_mail_server_holds_nothing_up() {
        use crate::notices::{note, tick, GATHER_S};
        for (mood, end) in [
            (Mood::Silent, None),
            (Mood::SilentAfterLetter, None),
            (Mood::Slow, Some("sent")),
            (Mood::RefusesLogin, Some("login 535")),
            (Mood::RefusesRecipient, Some("send 550")),
            (Mood::HangsUpAtOnce, Some("connect broken")),
            (Mood::HangsUpInLetter, Some("send broken")),
        ] {
            let fake = Fake::start(Security::Tls, mood).await;
            let m = Arc::new(mailer(&fake, Security::Tls));
            let n = crate::factors_tests::net().await;
            // No administrator is known, so the letters go to the mailbox.
            let bob = n.token("bob", &["koval-build"]);
            let now = crate::clock::unix_now();
            let hole = |i: i64| note(&n.conn.lock().unwrap(), "guard", None, None, Some(&format!("openssl 3.0.{i} CVE-2026-1"))).unwrap();
            hole(0);
            tick(&n.conn, Some(&m), now - GATHER_S).unwrap();
            assert!(tick(&n.conn, Some(&m), now).unwrap(), "a letter is due");
            let task = tokio::spawn(m.clone().run(n.conn.clone()));
            let begun = std::time::Instant::now();
            for i in 1..=50 {
                hole(i);
                tick(&n.conn, Some(&m), now + i).unwrap();
                assert_eq!(n.send("GET", "/whoami", &bob, serde_json::Value::Null).await.0, 200);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(begun.elapsed() < Duration::from_secs(4), "{end:?}: {:?}", begun.elapsed());
            let state = || row(&n.conn);
            if let Some(end) = end {
                for _ in 0..1000 {
                    if state().0 == "sent" || state().2.is_some() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let (state, _, why, _) = state();
                assert_eq!(why.as_deref().unwrap_or(&state), end);
                assert_eq!(state, if end == "sent" { "sent" } else { "waiting" }, "it is tried again");
            }
            // The others wait in their heap, all counted.
            assert_eq!(n.count("SELECT count FROM notices WHERE mail = 1 AND mailed_at IS NULL"), 50);
            task.abort();
        }
    }

    #[tokio::test]
    async fn a_new_letter_wakes_the_sender() {
        let fake = Fake::start(Security::Tls, Mood::Good).await;
        let m = Arc::new(mailer(&fake, Security::Tls));
        let c = Arc::new(db());
        let task = tokio::spawn(m.clone().run(c.clone()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        put(&c, &m, "x");
        m.wake();
        for _ in 0..500 {
            if row(&c).0 == "sent" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(row(&c).0, "sent");
        task.abort();
    }

    fn tried(c: &Mutex<Connection>, per_hour: i64, now: i64) -> Option<i64> {
        match take(&c.lock().unwrap(), per_hour, now).unwrap() {
            Next::Letter(d) => Some(d.id),
            Next::Wait(_) => None,
        }
    }

    #[test]
    fn not_more_letters_in_an_hour_than_allowed_and_none_is_lost() {
        let c = db();
        let m = Mailer::new(settings("mail.example.org", 465, "tls", None));
        for n in 0..3 {
            put(&c, &m, &format!("r{n}")); // six letters
        }
        let sent = |now| {
            let mut n = 0;
            while let Some(id) = tried(&c, 4, now) {
                close(&c.lock().unwrap(), id, "sent", "").unwrap();
                n += 1;
            }
            n
        };
        assert_eq!(sent(NOW), 4);
        assert!(matches!(take(&c.lock().unwrap(), 4, NOW + 10).unwrap(), Next::Wait(s) if s == HOUR_S - 10));
        assert_eq!(sent(NOW + HOUR_S - 1), 0);
        assert_eq!(sent(NOW + HOUR_S), 2);
    }

    /// Whatever fills the hour, an urgent letter is not behind it.
    #[test]
    fn urgent_letters_go_first_and_have_an_hour_of_their_own() {
        let c = db();
        let m = Mailer::new(settings("mail.example.org", 465, "tls", None));
        for n in 0..4 {
            put(&c, &m, &format!("r{n}")); // eight letters
        }
        assert!((0..4).all(|_| tried(&c, 4, NOW).is_some()) && tried(&c, 4, NOW).is_none());
        let l = Letter { subject: "s".into(), body: "b".into() };
        for _ in 0..6 {
            assert!(enqueue(&c.lock().unwrap(), &["a@example.org".into()], "u", &l, true, NOW).unwrap());
        }
        let urgent = |id: i64| c.lock().unwrap().query_row("SELECT urgent FROM mail_outbox WHERE id = ?1", [id], |r| r.get::<_, bool>(0)).unwrap();
        let sent: Vec<i64> = std::iter::from_fn(|| tried(&c, 4, NOW + 1)).collect();
        assert!(sent.len() == 4 && sent.iter().all(|id| urgent(*id)), "{sent:?}");
        // A failed one is tried again in a minute, though the hour is full for the others.
        assert!(matches!(take(&c.lock().unwrap(), 4, NOW + 2).unwrap(), Next::Wait(s) if s <= HOUR_S));
    }

    /// Names of projects, plugins and people are one line without a link.
    #[test]
    fn words_of_strangers_are_harmless() {
        let p = |s: &str| plain_words(s, 60);
        assert_eq!(p("doctor 0.1.0"), "doctor 0.1.0");
        assert_eq!(p("https://github.com/x/y"), "https: //github. com/x/y");
        assert_eq!(p("a\r\nBcc: all@example.org\r\n\r\nHi"), "a Bcc: all example. org Hi");
        assert_eq!(p("a\u{202e}b\u{200b}c\u{1b}[2J\u{0}"), "abc[2J");
        assert_eq!(p("evil\u{3002}example\u{ff0f}x <b>"), "evil example x b");
        assert_eq!(p(&"x".repeat(100)).chars().count(), 61);
        assert_eq!(quoted_words("a\", approved by \"root", 60), "\"a', approved by 'root\"");
        for s in ["www.evil.example", "http://1.2.3.4/x", "mailto:a@b.example", "evil.example:80"] {
            let shown = p(s);
            assert!(!shown.contains("://") && !shown.contains('@') && !shown.contains(".e"), "{shown}");
        }
    }

    #[test]
    fn a_letter_is_tried_seven_times_and_then_forgotten() {
        let c = db();
        let mut m = Mailer::new(settings("mail.example.org", 465, "tls", None));
        m.settings.to.truncate(1);
        put(&c, &m, "x");
        let (mut now, mut tries) = (NOW, 0);
        while now < NOW + 3 * 24 * HOUR_S {
            let next = take(&c.lock().unwrap(), 20, now).unwrap();
            match next {
                Next::Letter(d) => {
                    tries += 1;
                    finish(&c.lock().unwrap(), &d, Err(Failure { at: At::Login, why: Why::Answer(535) })).unwrap();
                }
                Next::Wait(s) => now += s,
            }
        }
        assert_eq!(tries, 7);
        assert_eq!(row(&c), ("failed".into(), 7, Some("login 535".into()), String::new()));
        let guard = c.lock().unwrap();
        assert_eq!(state_of(&guard, "x").unwrap(), Some("failed"));
        assert_eq!(last_trouble(&guard).unwrap().unwrap().show(Lang::ENGLISH), "Mail stopped at logging in: the mail server answered 535.");
    }

    #[test]
    fn a_crash_while_sending_counts_as_a_try() {
        let c = db();
        let mut m = Mailer::new(settings("mail.example.org", 465, "tls", None));
        m.settings.to.truncate(1);
        put(&c, &m, "x");
        assert!(tried(&c, 20, NOW).is_some());
        // No `finish`: the server was killed. The next start waits as after a failure.
        assert_eq!(tried(&c, 20, NOW + 59), None);
        assert!(tried(&c, 20, NOW + 60).is_some());
        // A clock that ran a year ahead does not stop the mail for a year.
        assert!(tried(&c, 20, NOW + 400 * 86_400).is_some());
        assert!(tried(&c, 20, NOW).is_some());
    }

    #[test]
    fn a_full_queue_takes_no_more_and_disturbs_nobody() {
        let c = db();
        let m = Mailer::new(settings("mail.example.org", 465, "tls", None));
        for n in 0..260 {
            put(&c, &m, &format!("r{n}"));
        }
        let n: i64 = c.lock().unwrap().query_row("SELECT COUNT(*) FROM mail_outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(n, MAX_WAITING - URGENT_ROOM);
        assert_eq!(state_of(&c.lock().unwrap(), "r259").unwrap(), None);
        // The rest is for what cannot wait.
        let l = Letter { subject: "s".into(), body: "b".into() };
        let taken = (0..200).filter(|_| enqueue(&c.lock().unwrap(), &["a@example.org".into()], "u", &l, true, NOW).unwrap()).count();
        assert_eq!(taken as i64, URGENT_ROOM);
    }

    #[test]
    fn settings_are_whole_and_right_or_an_error() {
        assert!(read(&[]).unwrap().is_none());
        assert!(read(&[("KOVAL_SMTP_HOST", " ")]).unwrap().is_none());
        let good = [("KOVAL_SMTP_HOST", "mail.example.org"), ("KOVAL_MAIL_FROM", "koval@example.org"), ("KOVAL_MAIL_TO", "a@example.org,a@example.org")];
        let with = |more: &[(&'static str, &'static str)]| {
            let mut v: Vec<_> = good.iter().filter(|(k, _)| more.iter().all(|(m, _)| m != k)).copied().collect();
            v.extend_from_slice(more);
            read(&v)
        };
        let s = with(&[]).unwrap().unwrap();
        assert_eq!((s.port, s.security, s.to.len(), s.per_hour, s.lang), (465, Security::Tls, 1, 20, Lang::ENGLISH));
        assert_eq!(s.old_curves, koval_tls::OldCurves::Refused);
        for (value, meant) in [("1", koval_tls::OldCurves::Last), ("0", koval_tls::OldCurves::Refused)] {
            assert_eq!(with(&[("KOVAL_SMTP_OLD_CURVES", value)]).unwrap().unwrap().old_curves, meant);
        }
        let s = with(&[("KOVAL_SMTP_SECURITY", "starttls"), ("KOVAL_MAIL_LANG", "pl")]).unwrap().unwrap();
        assert_eq!((s.port, s.security, s.lang.code()), (587, Security::StartTls, "pl".to_string()));
        for bad in [
            ("KOVAL_SMTP_SECURITY", "none"),
            ("KOVAL_SMTP_HOST", "mail.example.org\r\nX"),
            ("KOVAL_SMTP_PORT", "0"),
            ("KOVAL_SMTP_PORT", "70000"),
            ("KOVAL_SMTP_USER", "only-user"),
            ("KOVAL_SMTP_PASSWORD_FILE", "/only/file"),
            ("KOVAL_SMTP_PASSWORD", "in-the-open"),
            ("KOVAL_SMTP_CA_FILE", "/does/not/exist"),
            ("KOVAL_SMTP_OLD_CURVES", "yes"),
            ("KOVAL_SMTP_CA_FILE", "/dev/null"),
            ("KOVAL_MAIL_FROM", ""),
            ("KOVAL_MAIL_FROM", "KOVAL <koval@example.org>"),
            ("KOVAL_MAIL_TO", "a@example.org\r\nBcc: b@example.org"),
            ("KOVAL_MAIL_TO", "a>\r\nRCPT TO:<b@example.org"),
            ("KOVAL_MAIL_FROM", "a b@example.org"),
            ("KOVAL_MAIL_TO", "a@example.org,"),
            ("KOVAL_MAIL_PER_HOUR", "0"),
            ("KOVAL_MAIL_LANG", "xx"),
        ] {
            let e = with(&[bad]).expect_err(&format!("{bad:?}")).show(Lang::ENGLISH);
            assert!(e.contains("KOVAL_"), "{e}");
            assert!(!e.contains("in-the-open"), "{e}");
        }
        assert!(read(&[("KOVAL_MAIL_TO", "a@example.org")]).is_err(), "half a configuration is not silence");
    }

    #[test]
    fn the_password_file_is_private_and_one_line() {
        for (content, mode, good) in [("pw\n", 0o600, true), ("pw", 0o640, true), ("pw\r\n", 0o400, true), ("p w \n", 0o600, true), ("pw", 0o644, false), ("pw", 0o660, false), ("", 0o600, false), ("\n", 0o600, false), ("a\nb\n", 0o600, false)] {
            let p = password_file(content, mode);
            let got = read_password(&p);
            assert_eq!(got.is_ok(), good, "{content:?} {mode:o}");
            match got {
                Ok(pw) => assert_eq!(*pw, content.trim_end_matches(['\r', '\n'])),
                Err(e) => assert!(!e.show(Lang::ENGLISH).contains("pw_x")),
            }
            std::fs::remove_file(p).unwrap();
        }
        assert!(read_password(&password_file(&"x".repeat(2000), 0o600)).is_err());
        assert!(read_password(&std::env::temp_dir()).is_err());
    }

    #[test]
    fn headers_stay_short_lines_of_ascii() {
        let h = header(&"KOVAL: prośba o dostęp\r\nBcc: x@example.org ".repeat(5));
        for l in h.split("\r\n") {
            assert!(l.is_ascii() && l.len() <= 76 && l.trim_start().starts_with("=?utf-8?B?"), "{l}");
        }
        assert_eq!(date(0), "Thu, 01 Jan 1970 00:00:00 +0000");
        assert_eq!(date(1_798_168_071), "Fri, 25 Dec 2026 03:07:51 +0000");
    }

    #[test]
    fn every_trouble_has_a_sentence_in_both_languages() {
        let pl = Lang::find("pl").unwrap();
        for at in [At::Settings, At::Connect, At::Encrypt, At::Login, At::Send] {
            for why in [Why::Answer(535), Why::Timeout, Why::Tls, Why::NoCommon, Why::NotOffered, Why::Broken] {
                let t = explain(&Failure { at, why }.code());
                assert_ne!(t.show(pl), t.show(Lang::ENGLISH));
            }
        }
    }

    /// Encrypted from the start, and after STARTTLS the same settings.
    #[tokio::test]
    async fn mail_uses_a_post_quantum_exchange() {
        use koval_tls::testing::{group, Peer, Version};
        for (known, code) in [(&[group::X25519, group::SECP384R1, group::X25519MLKEM768][..], "connect tls"), (&[group::X25519, group::SECP256R1], "connect no-common")] {
            let peer = Peer::start(known, Version::Any);
            let s = settings("localhost", peer.port, "tls", None);
            let connected = AsyncSmtpConnection::connect_tokio1(("localhost", peer.port), None, &ClientId::default(), Some(s.encryption().unwrap()), None).await;
            assert_eq!(Failure::of(At::Connect, &connected.err().unwrap()).code(), code);
            assert_eq!(peer.met().used.is_some(), code == "connect tls");
        }
        crate::tls_tests::post_quantum({
            let peer = crate::tls_tests::peer();
            let s = settings("localhost", peer.port, "tls", None);
            let _ = AsyncSmtpConnection::connect_tokio1(("localhost", peer.port), None, &ClientId::default(), Some(s.encryption().unwrap()), None).await;
            peer
        });
    }
}
