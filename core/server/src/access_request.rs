//! "Request for access": somebody who is signed in but has no role here types
//! an invitation password that an administrator gave them, and the
//! administrators see a request with the person's number. It gives no right:
//! roles are given only by root, in the role file.
//!
//! An invitation password works once, within seven days. It is kept as
//! SHA-384 over its purpose and its 100 random bits, so it survives a restart
//! and a stolen database gives nothing to guess (an install code of
//! `passes.rs` is short, therefore it needs a key in memory). It lives in a
//! table of its own and has a length of its own: no other code works here, and
//! it works nowhere else.
//!
//! A person without a role has no row in `tokens`; here they are the pair of
//! issuer and number. Name and address were typed by a stranger: they are
//! cleaned before they are stored, and only [`Person`] holds the raw ones.

use std::io::Read as _;

use koval_lang::{text, Lang, Text};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha384};

use crate::mail::{self, Letter, Mailer};

/// How long an invitation password can be typed.
pub const INVITATION_TTL_S: i64 = 7 * DAY_S;
/// Invitations of one administrator that can be used at the same time.
pub const OPEN_INVITATIONS: i64 = 20;
/// Wrong passwords of one account within a day; after them none is looked at.
pub const WRONG_PER_DAY: i64 = 5;
const DAY_S: i64 = 24 * 3600;
/// Used and closed rows older than this are removed.
const KEEP_S: i64 = 30 * DAY_S;
/// As in `passes.rs`: 32 symbols, without 0, 1, I and O.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 20;
const GROUP: usize = 5;
const PURPOSE: &[u8] = b"koval invitation v1\n";
const MAX_NAME: usize = 64;
const MAX_LABEL: usize = 80;
/// OpenID Connect Core, section 2: `sub` has at most 255 ASCII characters.
const MAX_SUBJECT: usize = 255;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS access_invitations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            made_by INTEGER NOT NULL REFERENCES tokens(id),
            label TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            code_hash TEXT NOT NULL UNIQUE,
            used_at INTEGER,
            ended_at INTEGER,
            note TEXT
        );
        CREATE TABLE IF NOT EXISTS access_requests (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            issuer TEXT NOT NULL,
            subject TEXT NOT NULL,
            name TEXT,
            email TEXT,
            email_verified INTEGER NOT NULL,
            invitation INTEGER NOT NULL,
            invited_by INTEGER NOT NULL,
            created_at INTEGER NOT NULL,
            closed_at INTEGER
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_access_one_open ON access_requests(issuer, subject) WHERE closed_at IS NULL;
        CREATE TABLE IF NOT EXISTS access_wrong (
            person TEXT NOT NULL,
            at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_access_wrong ON access_wrong(person);",
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The one answer to a wrong, used, old, withdrawn or foreign password.
    Code,
    /// Five wrong ones in a day: nothing was looked at.
    TooManyWrong,
    /// This person's request is already waiting; the password was not used.
    Waiting,
    /// The provider's number of this person cannot be shown as it is.
    Number,
    /// The administrator has too many open invitations.
    TooManyOpen,
    /// A newer sign-in of the administrator came without the right to invite.
    Role,
    Failed(String),
}

impl Refused {
    pub fn text(&self) -> Text {
        match self {
            Refused::Code => text!("This invitation password is not valid. Ask the administrator who gave it to you for a new one."),
            Refused::TooManyWrong => text!("Too many wrong invitation passwords from this account. Try again tomorrow."),
            Refused::Waiting => text!("Your request is already waiting for the administrators."),
            Refused::Number => text!("Your number from the identity provider has an unusual form. Tell an administrator."),
            Refused::TooManyOpen => text!("Twenty invitations of yours are open. Withdraw one first."),
            Refused::Role => text!("A newer sign-in of yours came without the right to invite. Sign in again."),
            Refused::Failed(_) => text!("The request could not be stored. Try again later."),
        }
    }
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        Refused::Failed(e.to_string())
    }
}

/// Takes the write lock at the start, so that nobody writes between the
/// check and the use.
fn begin(conn: &Connection) -> Result<Transaction<'_>, rusqlite::Error> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn new_code() -> std::io::Result<String> {
    let mut bytes = [0u8; CODE_LEN];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    // 32 divides 256, so every symbol is as likely as any other.
    let symbols: Vec<char> = bytes.iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    Ok(symbols.chunks(GROUP).map(|g| g.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// What a person typed or pasted: capitals, without dashes and blanks.
fn code_hash(code: &str) -> String {
    let typed: String = code.chars().filter(|c| *c != '-' && !c.is_whitespace()).take(2 * CODE_LEN).collect();
    hex(&Sha384::new().chain_update(PURPOSE).chain_update(typed.to_ascii_uppercase()).finalize())
}

fn purge(conn: &Connection, now: i64) -> Result<(), rusqlite::Error> {
    // Rows from the future are left over from a clock that was wrong.
    conn.execute("DELETE FROM access_wrong WHERE at <= ?1 - ?2 OR at > ?1 + ?2", [now, DAY_S])?;
    conn.execute("DELETE FROM access_requests WHERE closed_at < ?1 - ?2", [now, KEEP_S])?;
    conn.execute("DELETE FROM access_invitations WHERE expires_at < ?1 - ?2", [now, KEEP_S]).map(drop)
}

pub struct Invited {
    pub id: i64,
    /// Shown once, never stored.
    pub code: String,
    pub expires_at: i64,
}

/// A new invitation password of administrator `maker` (their row in `tokens`).
/// `label` is the administrator's own note, such as whom it is for.
pub fn invite(conn: &Connection, maker: i64, label: &str, now: i64) -> Result<Invited, Refused> {
    let tx = begin(conn)?;
    purge(&tx, now)?;
    // An invitation outlives the token it is made with.
    if tx.query_row(&format!("SELECT {ROLE_LOST}"), [maker], |r| r.get(0))? {
        return Err(Refused::Role);
    }
    let open: i64 = tx.query_row(
        "SELECT COUNT(*) FROM access_invitations WHERE made_by = ?1 AND used_at IS NULL AND ended_at IS NULL AND expires_at > ?2",
        [maker, now],
        |r| r.get(0),
    )?;
    if open >= OPEN_INVITATIONS {
        return Err(Refused::TooManyOpen);
    }
    let code = new_code().map_err(|e| Refused::Failed(e.to_string()))?;
    let expires_at = now + INVITATION_TTL_S;
    tx.execute(
        "INSERT INTO access_invitations (made_by, label, created_at, expires_at, code_hash) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![maker, clean(label, MAX_LABEL).unwrap_or_default(), now, expires_at, code_hash(&code)],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(Invited { id, code, expires_at })
}

/// Ends an invitation, whoever made it. `false`: there is no open one with this number.
pub fn withdraw(conn: &Connection, id: i64, now: i64) -> Result<bool, rusqlite::Error> {
    let n = conn.execute(
        "UPDATE access_invitations SET ended_at = ?2 WHERE id = ?1 AND used_at IS NULL AND ended_at IS NULL AND expires_at > ?2",
        [id, now],
    )?;
    Ok(n == 1)
}

/// Ends the open invitations of an administrator who was blocked or lost the role.
pub fn end_all_of(conn: &Connection, maker: i64, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE access_invitations SET ended_at = ?2 WHERE made_by = ?1 AND used_at IS NULL AND ended_at IS NULL",
        [maker, now],
    )
    .map(drop)
}

/// The provider's time may be ahead of ours by this much.
const IAT_AHEAD_S: i64 = DAY_S;

/// True when the newest token seen of a person did not give the right to
/// invite: as in `passes.rs`, by the provider's own times (`iat`), and in the
/// same second the token without the right wins.
const ROLE_LOST: &str = "EXISTS (SELECT 1 FROM tokens t WHERE t.id = ?1 AND IFNULL(t.no_invite_iat, -1) >= IFNULL(t.invite_iat, 0))";

/// Remembers a sign-in of `owner` with or without the right to invite. When the
/// newest token has none, their open invitations end. A token without a time
/// never proves the right newer, and takes it away as if issued now.
pub fn note_invite_role(conn: &Connection, owner: i64, invite: bool, iat: Option<u64>, now: i64) -> Result<(), rusqlite::Error> {
    let at = iat.map(|t| i64::try_from(t).unwrap_or(i64::MAX).min(now + IAT_AHEAD_S));
    if invite {
        let Some(at) = at else { return Ok(()) };
        return conn.execute("UPDATE tokens SET invite_iat = ?2 WHERE id = ?1 AND IFNULL(invite_iat, 0) < ?2", [owner, at]).map(drop);
    }
    conn.execute("UPDATE tokens SET no_invite_iat = ?2 WHERE id = ?1 AND IFNULL(no_invite_iat, -1) < ?2", [owner, at.unwrap_or(now)])?;
    if conn.query_row(&format!("SELECT {ROLE_LOST}"), [owner], |r| r.get(0))? {
        end_all_of(conn, owner, now)?;
    }
    Ok(())
}

/// As `passes::build_role_from_file`.
pub fn invite_role_from_file(conn: &Connection, owner: i64) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE tokens SET invite_iat = NULL, no_invite_iat = NULL WHERE id = ?1 AND (invite_iat IS NOT NULL OR no_invite_iat IS NOT NULL)", [owner]).map(drop)
}

/// An invitation in the administrators' list; never with its password.
#[derive(Debug, Serialize)]
pub struct Invitation {
    pub id: i64,
    /// `open`, `used`, `withdrawn` or `expired`.
    pub state: &'static str,
    pub made_by: i64,
    pub label: String,
    pub made_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    /// `reused`: somebody typed it again after it was used, so others may know it.
    pub note: Option<String>,
}

pub fn invitations(conn: &Connection, now: i64) -> Result<Vec<Invitation>, rusqlite::Error> {
    let mut q = conn.prepare(
        "SELECT id, made_by, label, created_at, expires_at, used_at, ended_at, note FROM access_invitations ORDER BY id DESC LIMIT 200",
    )?;
    let rows = q.query_map([], |r| {
        let (expires_at, used_at, ended): (i64, Option<i64>, Option<i64>) = (r.get(4)?, r.get(5)?, r.get(6)?);
        let state = match (used_at, ended) {
            (Some(_), _) => "used",
            (_, Some(_)) => "withdrawn",
            _ if expires_at <= now => "expired",
            _ => "open",
        };
        Ok(Invitation { id: r.get(0)?, state, made_by: r.get(1)?, label: r.get(2)?, made_at: r.get(3)?, expires_at, used_at, note: r.get(7)? })
    })?;
    rows.collect()
}

/// Who asks, from a token that was verified: a person signed in with their own
/// account, without a role. Nothing but the token's text may come in here.
pub struct Person<'a> {
    /// Exactly as the role file names the provider.
    pub issuer: &'a str,
    /// The number the role file knows people by (`subject_at`).
    pub subject: &'a str,
    pub name: Option<&'a str>,
    pub email: Option<&'a str>,
    /// Only a literal `true` of the provider.
    pub email_verified: bool,
}

impl Person<'_> {
    /// The key of the wrong tries: a stranger's number is not kept for them.
    fn key(&self) -> String {
        hex(&Sha384::digest(format!("{}\n{}", self.issuer, self.subject)))
    }
}

/// A number is shown as it is or not at all: a cleaned one would be another person's.
fn is_number(subject: &str) -> bool {
    !subject.is_empty() && subject.len() <= MAX_SUBJECT && subject.bytes().all(|b| b.is_ascii_graphic())
}

/// Since when a request of this person waits.
pub fn waiting_since(conn: &Connection, issuer: &str, subject: &str) -> Result<Option<i64>, rusqlite::Error> {
    conn.query_row(
        "SELECT created_at FROM access_requests WHERE issuer = ?1 AND subject = ?2 AND closed_at IS NULL",
        [issuer, subject],
        |r| r.get(0),
    )
    .optional()
}

/// Uses an invitation password up and makes the request; the letter to the
/// administrators is stored in the same transaction and sent later. Gives the
/// number of the request.
pub fn ask(conn: &Connection, person: &Person, code: &str, now: i64, mailer: Option<&Mailer>) -> Result<i64, Refused> {
    if !is_number(person.subject) {
        return Err(Refused::Number);
    }
    let tx = begin(conn)?;
    purge(&tx, now)?;
    if waiting_since(&tx, person.issuer, person.subject)?.is_some() {
        return Err(Refused::Waiting);
    }
    let key = person.key();
    let wrong: i64 = tx.query_row("SELECT COUNT(*) FROM access_wrong WHERE person = ?1", [&key], |r| r.get(0))?;
    if wrong >= WRONG_PER_DAY {
        return Err(Refused::TooManyWrong);
    }
    let hash = code_hash(code);
    let taken: Option<(i64, i64)> = tx
        .query_row(
            "UPDATE access_invitations SET used_at = ?2
             WHERE code_hash = ?1 AND used_at IS NULL AND ended_at IS NULL AND expires_at > ?2
               AND EXISTS (SELECT 1 FROM tokens t WHERE t.id = access_invitations.made_by AND t.is_active = 1)
             RETURNING id, made_by",
            params![hash, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((invitation, invited_by)) = taken else {
        tx.execute("INSERT INTO access_wrong (person, at) VALUES (?1, ?2)", params![key, now])?;
        tx.execute("UPDATE access_invitations SET note = 'reused' WHERE code_hash = ?1 AND used_at IS NOT NULL", [hash])?;
        // Kept although it is refused: this is the count.
        tx.commit()?;
        return Err(Refused::Code);
    };
    tx.execute(
        "INSERT INTO access_requests (issuer, subject, name, email, email_verified, invitation, invited_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            person.issuer,
            person.subject,
            person.name.and_then(|n| clean(n, MAX_NAME)),
            person.email.and_then(plain_email),
            person.email_verified,
            invitation,
            invited_by,
            now
        ],
    )?;
    let id = tx.last_insert_rowid();
    if let Some(m) = mailer {
        let request = one(&tx, id)?;
        mail::enqueue(&tx, m.settings(), &about(id), &letter(&request, m.settings().lang), now)?;
    }
    tx.commit()?;
    if let Some(m) = mailer {
        m.wake();
    }
    Ok(id)
}

fn about(id: i64) -> String {
    format!("access-request:{id}")
}

/// A request as the administrators see it.
#[derive(Debug, Serialize)]
pub struct Request {
    pub id: i64,
    pub issuer: String,
    pub subject: String,
    /// Cleaned; `None` when nothing was left or none was given.
    pub name: Option<String>,
    pub email: Option<String>,
    pub email_verified: bool,
    pub invitation: i64,
    /// The label of the invitation, written by its maker.
    pub invitation_label: Option<String>,
    pub invited_by: i64,
    pub made_at: i64,
    /// The entry for `people` in the role file, with no role in it.
    pub role_entry: String,
    /// `waiting`, `sent` or `failed`; `None` when no mail server is set.
    pub mail: Option<&'static str>,
}

/// In the order in which they stand in the role file.
#[derive(Serialize)]
struct Entry<'a> {
    subject: &'a str,
    koval_roles: [&'a str; 0],
    note: String,
}

fn day_and_time(at: i64) -> String {
    let t = crate::clock::Timestamp::from_second(at).map(crate::clock::stored).unwrap_or_default();
    t.get(..16).unwrap_or(&t).replace('T', " ")
}

const COLUMNS: &str = "SELECT r.id, r.issuer, r.subject, r.name, r.email, r.email_verified, r.invitation, i.label, r.invited_by, r.created_at
     FROM access_requests r LEFT JOIN access_invitations i ON i.id = r.invitation";

fn request(r: &rusqlite::Row) -> Result<Request, rusqlite::Error> {
    let (id, subject, invitation, made_at): (i64, String, i64, i64) = (r.get(0)?, r.get(2)?, r.get(6)?, r.get(9)?);
    let day = day_and_time(made_at);
    let note = format!("request {id}, invitation {invitation}, {}", day.get(..10).unwrap_or(&day));
    let role_entry = serde_json::to_string(&Entry { subject: &subject, koval_roles: [], note }).unwrap_or_default();
    Ok(Request {
        id,
        issuer: r.get(1)?,
        subject,
        name: r.get(3)?,
        email: r.get(4)?,
        email_verified: r.get(5)?,
        invitation,
        invitation_label: r.get(7)?,
        invited_by: r.get(8)?,
        made_at,
        role_entry,
        mail: None,
    })
}

fn one(conn: &Connection, id: i64) -> Result<Request, rusqlite::Error> {
    conn.query_row(&format!("{COLUMNS} WHERE r.id = ?1"), [id], request)
}

/// The open requests, newest first.
pub fn requests(conn: &Connection) -> Result<Vec<Request>, rusqlite::Error> {
    let mut q = conn.prepare(&format!("{COLUMNS} WHERE r.closed_at IS NULL ORDER BY r.id DESC LIMIT 200"))?;
    let mut all = q.query_map([], request)?.collect::<Result<Vec<_>, _>>()?;
    for r in &mut all {
        r.mail = mail::state_of(conn, &about(r.id))?;
    }
    Ok(all)
}

/// An administrator has dealt with a request. `false`: there is no open one with this number.
pub fn close(conn: &Connection, id: i64, now: i64) -> Result<bool, rusqlite::Error> {
    Ok(conn.execute("UPDATE access_requests SET closed_at = ?2 WHERE id = ?1 AND closed_at IS NULL", [id, now])? == 1)
}

/// The person has a role now: their request is done.
pub fn settled(conn: &Connection, issuer: &str, subject: &str, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE access_requests SET closed_at = ?3 WHERE issuer = ?1 AND subject = ?2 AND closed_at IS NULL",
        params![issuer, subject, now],
    )
    .map(drop)
}

/// The letter to the administrators. Its headers hold nothing of the person,
/// and it holds no link and nothing to press.
fn letter(r: &Request, lang: Lang) -> Letter {
    let none = text!("(none that can be shown)");
    let name = r.name.clone().map(Text::verbatim).unwrap_or_else(|| none.clone());
    let email = match &r.email {
        None => none,
        Some(e) if r.email_verified => text!("{address} (checked by the provider)", address = e),
        Some(e) => text!("{address} (NOT checked by the provider)", address = e),
    };
    let provider = r.issuer.trim_start_matches("https://").trim_start_matches("http://");
    let label = r.invitation_label.as_deref().filter(|l| !l.is_empty()).unwrap_or("-");
    let parts = [
        text!("Somebody who is signed in but has no role in KOVAL asks for access."),
        text!(
            "Number: {number}\nProvider: {provider}\nName: {name}\nE-mail: {email}\nInvitation: no. {invitation} ({label})\nTime: {time} UTC",
            number = r.subject,
            provider,
            name,
            email,
            invitation = r.invitation,
            label,
            time = day_and_time(r.made_at)
        ),
        text!("Name and e-mail are what the person wrote at the provider. They prove nothing. Ask the person, in a way you trust, whether this number is theirs."),
        text!("Nothing has been granted, and this message cannot grant anything. Access is given only by root on the server: in the role file, add this line to \"people\" and write the roles into the empty list. With an empty list the server refuses the file."),
        Text::verbatim(r.role_entry.clone()),
        text!("If you do not know this person, do nothing, or close the request in the panel. Open the panel yourself: KOVAL never sends a link to approve something."),
    ];
    Letter {
        subject: text!("KOVAL: request for access no. {id}", id = r.id).show(lang),
        body: parts.iter().map(|p| p.show(lang)).collect::<Vec<_>>().join("\n\n") + "\n",
    }
}

/// The common list of `passes.rs`, and what has no fixed look: the blank
/// Braille sign, private use and everything after the last language plane.
fn is_invisible(c: char) -> bool {
    crate::passes::invisible(c) || matches!(c, '\u{2800}' | '\u{e000}'..='\u{f8ff}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{10ffff}')
}

/// Punctuation that is not part of a name but of an address, a tag or a command,
/// also in its wide and small forms.
fn is_sign(c: char) -> bool {
    (c.is_ascii_punctuation() && !matches!(c, '\'' | '-' | '.' | ',' | '(' | ')'))
        || matches!(c, '\u{2024}'..='\u{2026}' | '\u{2044}' | '\u{2215}' | '\u{3002}' | '\u{fe50}'..='\u{fe6f}'
            | '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' | '\u{ff3b}'..='\u{ff40}' | '\u{ff5b}'..='\u{ff65}')
}

/// One line of a stranger's text that can be shown to an administrator. A dot
/// is followed by a blank, so that no mail program makes a link of it.
fn clean(raw: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    let mut count = 0;
    let mut gap = false;
    for c in raw.chars() {
        if c.is_whitespace() || c.is_control() || is_sign(c) {
            gap = true;
            continue;
        }
        if is_invisible(c) {
            continue;
        }
        let blank = !out.is_empty() && (gap || (out.ends_with('.') && c != '.'));
        if count + usize::from(blank) + 1 > max {
            break;
        }
        if blank {
            out.push(' ');
            count += 1;
        }
        gap = false;
        out.push(c);
        count += 1;
    }
    out.chars().any(char::is_alphanumeric).then_some(out)
}

/// An address in its plain form, or none. Stricter than for our own addresses:
/// a full domain, and no signs in front of it that belong to a web address.
fn plain_email(raw: &str) -> Option<String> {
    let (local, domain) = raw.split_once('@')?;
    let plain = local.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-'".contains(&b));
    (plain && domain.contains('.') && mail::is_address(raw)).then(|| raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::passes;
    use std::sync::{Arc, Barrier};

    const NOW: i64 = 1_782_000_000;
    const ISSUER: &str = "https://id.example.org/realms/koval";

    /// The server's own tables, with two administrators.
    fn made(path: &std::path::Path) -> Connection {
        let conn = crate::db::init_db(path).unwrap();
        migrate(&conn).unwrap(); // idempotent
        conn.execute_batch(
            "INSERT INTO tokens (id, token_hash, name, created_at, is_active) VALUES (1, 'a', 'oidc:anna', '', 1), (2, 'b', 'oidc:jan', '', 1);",
        )
        .unwrap();
        conn
    }

    fn db() -> Connection {
        made(std::path::Path::new(":memory:"))
    }

    /// A database file, removed at the end.
    struct File(std::path::PathBuf);
    impl File {
        fn new() -> File {
            let f = File(std::env::temp_dir().join(format!("koval_access_{}.db", uuid::Uuid::new_v4())));
            made(&f.0);
            f
        }
        fn open(&self) -> Connection {
            let c = Connection::open(&self.0).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(30)).unwrap();
            c
        }
    }
    impl Drop for File {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0).ok();
        }
    }

    fn who(subject: &str) -> Person<'_> {
        Person { issuer: ISSUER, subject, name: Some("Ola Nowak"), email: Some("ola@example.org"), email_verified: true }
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_good_password_makes_one_request_and_is_used_up() {
        let c = db();
        let i = invite(&c, 1, "Ola from sales", NOW).unwrap();
        assert_eq!(i.code.len(), 23, "{}", i.code);
        assert_eq!(i.expires_at, NOW + 7 * 24 * 3600);
        // As pasted from a message: small letters, blanks, a line end.
        let typed = format!(" {}\n", i.code.to_lowercase().replace('-', " "));
        let id = ask(&c, &who("777"), &typed, NOW + 5, None).unwrap();
        let all = requests(&c).unwrap();
        assert_eq!(all.len(), 1);
        let r = &all[0];
        assert_eq!((r.id, r.subject.as_str(), r.issuer.as_str(), r.invitation, r.invited_by), (id, "777", ISSUER, i.id, 1));
        assert_eq!((r.name.as_deref(), r.email.as_deref(), r.invitation_label.as_deref()), (Some("Ola Nowak"), Some("ola@example.org"), Some("Ola from sales")));
        assert_eq!(r.mail, None, "without a mail server the list says so");
        assert_eq!(waiting_since(&c, ISSUER, "777").unwrap(), Some(NOW + 5));
        assert_eq!(invitations(&c, NOW + 6).unwrap()[0].state, "used");
        assert_eq!(ask(&c, &who("888"), &i.code, NOW + 6, None), Err(Refused::Code));
        assert_eq!(invitations(&c, NOW + 6).unwrap()[0].note.as_deref(), Some("reused"));
        assert_eq!(count(&c, "tokens"), 2, "the person gets no account");
    }

    #[test]
    fn wrong_used_old_withdrawn_and_blocked_get_one_sentence_and_make_nothing() {
        let c = db();
        let used = invite(&c, 1, "", NOW).unwrap().code;
        ask(&c, &who("first"), &used, NOW, None).unwrap();
        let old = invite(&c, 1, "", NOW).unwrap().code;
        // The next two would still be young enough when they are tried.
        let withdrawn = invite(&c, 1, "", NOW + 60).unwrap();
        assert!(withdraw(&c, withdrawn.id, NOW + 60).unwrap());
        assert!(!withdraw(&c, withdrawn.id, NOW + 60).unwrap());
        let ended = invite(&c, 1, "", NOW + 60).unwrap().code;
        end_all_of(&c, 1, NOW + 60).unwrap();
        let blocked = invite(&c, 2, "", NOW + INVITATION_TTL_S).unwrap().code;
        c.execute("UPDATE tokens SET is_active = 0 WHERE id = 2", []).unwrap();
        let later = NOW + INVITATION_TTL_S;
        let mut answers = Vec::new();
        for (n, code) in [used.as_str(), &old, &withdrawn.code, &ended, &blocked, "", "ABCDE-ABCDE-ABCDE-ABCDE", "'; DROP TABLE tokens"].iter().enumerate() {
            answers.push(ask(&c, &who(&format!("p{n}")), code, later, None).unwrap_err().text().show(Lang::ENGLISH));
        }
        assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
        assert_eq!(requests(&c).unwrap().len(), 1);
        assert_eq!(count(&c, "mail_outbox"), 0);
    }

    #[test]
    fn it_works_to_the_last_second_of_seven_days() {
        let c = db();
        let a = invite(&c, 1, "", NOW).unwrap().code;
        ask(&c, &who("a"), &a, NOW + INVITATION_TTL_S - 1, None).unwrap();
        let b = invite(&c, 1, "", NOW).unwrap().code;
        assert_eq!(ask(&c, &who("b"), &b, NOW + INVITATION_TTL_S, None), Err(Refused::Code));
    }

    #[test]
    fn the_sixth_wrong_one_in_a_day_is_refused_and_a_good_one_with_it() {
        let c = db();
        let good = invite(&c, 1, "", NOW).unwrap().code;
        for n in 0..5 {
            assert_eq!(ask(&c, &who("x"), "wrong", NOW + n, None), Err(Refused::Code));
        }
        assert_eq!(ask(&c, &who("x"), "wrong", NOW + 9, None), Err(Refused::TooManyWrong));
        assert_eq!(ask(&c, &who("x"), &good, NOW + 9, None), Err(Refused::TooManyWrong));
        assert_eq!(count(&c, "access_wrong"), 5, "refused tries leave no more rows");
        // The same number at another provider is another person.
        let other = Person { issuer: "https://other.example.org", ..who("x") };
        assert_eq!(ask(&c, &other, "wrong", NOW + 9, None), Err(Refused::Code));
        // The refused good one was not used up, and a day later it works.
        assert_eq!(ask(&c, &who("x"), &good, NOW + DAY_S - 1, None), Err(Refused::TooManyWrong));
        ask(&c, &who("x"), &good, NOW + DAY_S, None).unwrap();
    }

    #[test]
    fn a_good_password_does_not_start_the_count_again() {
        let c = db();
        for _ in 0..4 {
            assert_eq!(ask(&c, &who("x"), "wrong", NOW, None), Err(Refused::Code));
        }
        let good = invite(&c, 1, "", NOW).unwrap().code;
        let id = ask(&c, &who("x"), &good, NOW, None).unwrap();
        close(&c, id, NOW).unwrap();
        assert_eq!(ask(&c, &who("x"), "wrong", NOW, None), Err(Refused::Code));
        assert_eq!(ask(&c, &who("x"), "wrong", NOW, None), Err(Refused::TooManyWrong));
    }

    #[test]
    fn a_clock_that_was_wrong_locks_nobody_out_for_long() {
        let c = db();
        for _ in 0..5 {
            assert_eq!(ask(&c, &who("x"), "wrong", NOW + 400 * DAY_S, None), Err(Refused::Code));
        }
        assert_eq!(ask(&c, &who("x"), "wrong", NOW, None), Err(Refused::Code));
    }

    #[test]
    fn one_open_request_per_person_and_the_second_password_stays_good() {
        let c = db();
        let a = invite(&c, 1, "", NOW).unwrap().code;
        let b = invite(&c, 1, "", NOW).unwrap().code;
        let id = ask(&c, &who("7"), &a, NOW, None).unwrap();
        assert_eq!(ask(&c, &who("7"), &b, NOW, None), Err(Refused::Waiting));
        // Not even a direct write makes two.
        assert!(c.execute("INSERT INTO access_requests (issuer, subject, email_verified, invitation, invited_by, created_at) VALUES (?1, '7', 0, 1, 1, 1)", [ISSUER]).is_err());
        assert!(close(&c, id, NOW).unwrap());
        assert!(!close(&c, id, NOW).unwrap());
        ask(&c, &who("7"), &b, NOW, None).unwrap();
        settled(&c, ISSUER, "7", NOW).unwrap();
        assert!(requests(&c).unwrap().is_empty());
    }

    #[test]
    fn codes_of_other_purposes_do_not_work_here_nor_these_there() {
        let c = db();
        let (project, git_ref) = ("https://example.com/a/b", "HEAD");
        let install = passes::make(&c, 1, project, git_ref, "192.0.2.1", NOW).unwrap().code;
        let invitation = invite(&c, 1, "", NOW).unwrap().code;
        assert_eq!(ask(&c, &who("7"), &install, NOW, None), Err(Refused::Code));
        assert!(matches!(passes::exchange(&c, &invitation, project, git_ref, "192.0.2.1", NOW), Err((passes::Refused::Code, _))));
        assert!(matches!(passes::find(&c, &invitation, NOW), Err(passes::Refused::Pass)));
        // Both still work where they belong.
        assert!(passes::exchange(&c, &install, project, git_ref, "192.0.2.1", NOW).is_ok());
        ask(&c, &who("7"), &invitation, NOW, None).unwrap();
        // The purpose is in the digest, not only in the table.
        assert_ne!(code_hash("ABC"), hex(&Sha384::digest("ABC")));
    }

    #[test]
    fn nothing_in_the_database_is_the_password() {
        let f = File::new();
        let c = f.open();
        let code = invite(&c, 1, "for Ola", NOW).unwrap().code;
        ask(&c, &who("7"), "SECRET-TYPED-WRONG", NOW, None).unwrap_err();
        drop(c);
        let bytes = std::fs::read(&f.0).unwrap();
        let has = |s: &str| bytes.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(has("for Ola"), "the test reads the right file");
        assert!(!has(&code) && !has(&code.replace('-', "")) && !has("SECRET") && !has("TYPED"));
    }

    #[test]
    fn invitations_and_limits_hold_across_a_restart() {
        let f = File::new();
        let code = invite(&f.open(), 1, "", NOW).unwrap().code;
        for _ in 0..5 {
            assert_eq!(ask(&f.open(), &who("bad"), "wrong", NOW, None), Err(Refused::Code));
        }
        assert_eq!(ask(&f.open(), &who("bad"), &code, NOW, None), Err(Refused::TooManyWrong));
        ask(&f.open(), &who("good"), &code, NOW, None).unwrap();
        assert_eq!(ask(&f.open(), &who("good"), &code, NOW, None), Err(Refused::Waiting));
    }

    /// `n` threads with a connection each start `f` together.
    fn together<T: Send + 'static>(file: &File, n: usize, f: impl Fn(&Connection, usize) -> T + Send + Sync + 'static) -> Vec<T> {
        let (gate, f) = (Arc::new(Barrier::new(n)), Arc::new(f));
        let threads: Vec<_> = (0..n)
            .map(|i| {
                let (c, gate, f) = (file.open(), gate.clone(), f.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    f(&c, i)
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    }

    #[test]
    fn of_many_at_once_one_wins_and_the_limit_counts_exactly() {
        let f = File::new();
        let code = invite(&f.open(), 1, "", NOW).unwrap().code;
        let got = together(&f, 8, move |c, i| ask(c, &who(&format!("p{i}")), &code, NOW, None));
        assert_eq!(got.iter().filter(|r| r.is_ok()).count(), 1, "{got:?}");
        assert_eq!(got.iter().filter(|r| **r == Err(Refused::Code)).count(), 7, "{got:?}");

        let got = together(&f, 12, |c, _| ask(c, &who("one"), "wrong", NOW, None));
        assert_eq!(got.iter().filter(|r| **r == Err(Refused::Code)).count(), 5, "{got:?}");
        assert_eq!(got.iter().filter(|r| **r == Err(Refused::TooManyWrong)).count(), 7, "{got:?}");

        let codes: Vec<String> = (0..6).map(|_| invite(&f.open(), 1, "", NOW).unwrap().code).collect();
        let got = together(&f, 6, move |c, i| ask(c, &who("same"), &codes[i], NOW, None));
        assert_eq!(got.iter().filter(|r| r.is_ok()).count(), 1, "{got:?}");
        assert_eq!(got.iter().filter(|r| **r == Err(Refused::Waiting)).count(), 5, "{got:?}");

        let got = together(&f, 24, |c, _| invite(c, 2, "", NOW).is_ok());
        assert_eq!(got.iter().filter(|ok| **ok).count(), 20);
    }

    #[test]
    fn a_strange_number_is_refused_never_changed() {
        let c = db();
        let code = invite(&c, 1, "", NOW).unwrap().code;
        for bad in ["", "7\u{202e}8", "7 8", "7\n8", "żółw", &"9".repeat(256)] {
            assert_eq!(ask(&c, &who(bad), &code, NOW, None), Err(Refused::Number), "{bad:?}");
        }
        ask(&c, &who(&"9".repeat(255)), &code, NOW, None).unwrap();
    }

    #[test]
    fn names_are_one_harmless_line() {
        let n = |s: &str| clean(s, MAX_NAME);
        assert_eq!(n("Zażółć Gęślą-Jaźń O'Brien (IT), jr.").as_deref(), Some("Zażółć Gęślą-Jaźń O'Brien (IT), jr."));
        assert_eq!(n("李小龍 Мария").as_deref(), Some("李小龍 Мария"));
        assert_eq!(n("Ola\r\nBcc: all@example.org\r\n\r\nHi").as_deref(), Some("Ola Bcc all example. org Hi"));
        assert_eq!(n("a\u{202e}b\u{2066}c\u{200b}d\u{61c}e\u{e0041}f\u{ad}").as_deref(), Some("abcdef"));
        assert_eq!(n("x\u{2028}y\u{85}z\u{0}w\u{1b}[31m").as_deref(), Some("x y z w 31m"));
        assert_eq!(n("see https://evil.example/ok?a=1").as_deref(), Some("see https evil. example ok a 1"));
        assert_eq!(n("www.evil.example").as_deref(), Some("www. evil. example"));
        assert_eq!(n("evil\u{3002}example\u{ff0f}x").as_deref(), Some("evil example x"));
        assert_eq!(n("<b>{number}</b>").as_deref(), Some("b number b"));
        assert_eq!(n(" \u{200b}\n.. "), None);
        assert_eq!(n(&"ą".repeat(500)).unwrap().chars().count(), MAX_NAME);
        assert_eq!(n(&"a.".repeat(500)).unwrap().chars().count(), MAX_NAME);
        for bad in ["a@b", "a b@example.org", "a@example.org\r\nBcc: x@example.org", "ą@example.org", "<a@example.org>", "a@@example.org", "http://x@example.org", "evil.example/x@example.org", "a@example..org", ""] {
            assert_eq!(plain_email(bad), None, "{bad:?}");
        }
        assert_eq!(plain_email("o.la+x@mail.example.org").as_deref(), Some("o.la+x@mail.example.org"));
    }

    fn sample(person: &Person, lang: Lang) -> Letter {
        let c = db();
        let code = invite(&c, 1, "for {number} from sales", NOW).unwrap().code;
        let id = ask(&c, person, &code, NOW, None).unwrap();
        letter(&one(&c, id).unwrap(), lang)
    }

    #[test]
    fn the_letter_has_number_and_empty_role_entry_and_no_link() {
        let evil = Person {
            issuer: "https://accounts.google.com",
            subject: "000000000000000000001",
            name: Some("Approve\r\nSubject: here {number} https://evil.example/yes"),
            email: Some("boss@example.org"),
            email_verified: false,
        };
        for (code, not_checked) in [("en", "(NOT checked by the provider)"), ("pl", "(dostawca go NIE sprawdził)")] {
            let l = sample(&evil, Lang::find(code).unwrap());
            assert!(l.subject.starts_with("KOVAL: ") && l.subject.ends_with(" 1") && !l.subject.contains("Approve"), "{}", l.subject);
            let entry = l.body.lines().find(|x| x.starts_with('{')).expect("role entry");
            assert_eq!(entry, r#"{"subject":"000000000000000000001","koval_roles":[],"note":"request 1, invitation 1, 2026-06-21"}"#);
            for link in ["://", "www.", "<", "evil.example", "mailto:", "\r"] {
                assert!(!l.body.contains(link), "{link}: {}", l.body);
            }
            assert!(l.body.contains("Approve Subject here number https evil. example yes\n"), "{}", l.body);
            assert!(l.body.contains(not_checked), "{}", l.body);
            assert!(l.body.contains("accounts.google.com") && l.body.contains("2026-06-21"));
        }
        assert_ne!(sample(&evil, Lang::ENGLISH).body, sample(&evil, Lang::find("pl").unwrap()).body);
    }

    #[test]
    fn a_number_with_quotes_stays_one_value_of_the_entry() {
        let l = sample(&who(r#"7","koval_roles":["koval-admin"],"x":"\"#), Lang::ENGLISH);
        let entry = l.body.lines().find(|x| x.starts_with('{')).unwrap();
        let v: serde_json::Value = serde_json::from_str(entry).unwrap();
        assert_eq!(v["subject"], r#"7","koval_roles":["koval-admin"],"x":"\"#);
        assert_eq!(v["koval_roles"], serde_json::json!([]));
    }

    #[test]
    fn the_role_file_takes_the_entry_only_after_root_filled_it() {
        let c = db();
        let code = invite(&c, 1, "", NOW).unwrap().code;
        ask(&c, &who("000000000000000000009"), &code, NOW, None).unwrap();
        let entry = requests(&c).unwrap().remove(0).role_entry;
        let example = include_str!("rolemap/testdata/role-mapping.google.example.json");
        let plugins = crate::rolemap::PluginActions::new();
        let load = |entry: &str| {
            let file = example.replacen("\"people\": [", &format!("\"people\": [\n{entry},"), 1);
            assert!(file.contains(entry));
            let checks = crate::rolemap::Checks { env_issuer: None, allow_no_admin: false, plugins: &plugins };
            crate::rolemap::read(file.as_bytes()).unwrap().check(&checks).map(drop)
        };
        assert!(load(&entry).is_err(), "an empty list of roles");
        load(&entry.replace("[]", "[\"koval-build\"]")).unwrap();
    }

    #[test]
    fn request_and_letters_are_stored_together() {
        let c = db();
        let vars = [("KOVAL_SMTP_HOST", "mail.example.org"), ("KOVAL_MAIL_FROM", "koval@example.org"), ("KOVAL_MAIL_TO", "a@example.org,b@example.org")];
        let settings = mail::Settings::from_lookup(&|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()));
        let m = Mailer::new(settings.unwrap().unwrap());
        let code = invite(&c, 1, "", NOW).unwrap().code;
        ask(&c, &who("7"), "wrong", NOW, Some(&m)).unwrap_err();
        assert_eq!(count(&c, "mail_outbox"), 0, "a wrong password sends nothing");
        ask(&c, &who("7"), &code, NOW, Some(&m)).unwrap();
        ask(&c, &who("7"), &code, NOW, Some(&m)).unwrap_err();
        assert_eq!(count(&c, "mail_outbox"), 2, "one for each administrator");
        assert_eq!(requests(&c).unwrap()[0].mail, Some("waiting"));
        // Letters that cannot be stored take the request with them: the password stays good.
        let again = invite(&c, 1, "", NOW).unwrap().code;
        c.execute_batch("ALTER TABLE mail_outbox RENAME TO gone").unwrap();
        assert!(matches!(ask(&c, &who("8"), &again, NOW, Some(&m)), Err(Refused::Failed(_))));
        c.execute_batch("ALTER TABLE gone RENAME TO mail_outbox").unwrap();
        ask(&c, &who("8"), &again, NOW, Some(&m)).unwrap();
    }

    #[test]
    fn old_rows_go_away_and_open_requests_stay() {
        let c = db();
        let codes: Vec<String> = (0..2).map(|_| invite(&c, 1, "", NOW).unwrap().code).collect();
        let done = ask(&c, &who("done"), &codes[0], NOW, None).unwrap();
        ask(&c, &who("open"), &codes[1], NOW, None).unwrap();
        close(&c, done, NOW).unwrap();
        ask(&c, &who("x"), "wrong", NOW + 60 * DAY_S, None).unwrap_err();
        assert_eq!((count(&c, "access_invitations"), count(&c, "access_requests")), (0, 1));
        assert_eq!(requests(&c).unwrap()[0].subject, "open");
    }
}
