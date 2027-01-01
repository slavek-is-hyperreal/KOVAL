//! Local administration commands: `server admin ...`.
//!
//! These run on the server host; there is no HTTP route for them. Those here
//! open the database file directly; the dangerous acts are in `crate::emergency`.

use crate::clock::{self, secs, Duration, Timestamp};
use crate::{auth, db};
use koval_lang::{text, Text};
use std::path::{Path, PathBuf};

/// Name of the file (in the data directory) that receives a break-glass token.
pub const BREAK_GLASS_FILE: &str = "break_glass_token";
/// Longest allowed lifetime of a break-glass token.
pub const MAX_TTL_HOURS: i64 = 24;

/// Parses `90s`, `30m`, `1h`, `2d`-style durations (s, m, h only; capped at 24 h).
pub fn parse_ttl(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let bad = || format!("bad --ttl '{s}' (examples: 30m, 1h)");
    let unit = match s.chars().last() {
        Some('s') => 1,
        Some('m') => 60,
        Some('h') => 3600,
        _ => return Err(bad()),
    };
    let n: i64 = s[..s.len() - 1].parse().map_err(|_| bad())?;
    // Range-checked as a number, so that no input can overflow a duration.
    match n.checked_mul(unit) {
        Some(v) if (1..=MAX_TTL_HOURS * 3600).contains(&v) => Ok(secs(v)),
        _ => Err(format!("--ttl must be between 1 second and {MAX_TTL_HOURS} hours")),
    }
}

/// Creates an expiring admin token that needs no identity provider, revoking any
/// earlier break-glass token. The plaintext goes to `<secret_dir>/break_glass_token`
/// with mode 0600; it is returned only so the caller may print it on request.
pub fn break_glass(conn: &rusqlite::Connection, secret_dir: &Path, ttl: Duration, now: Timestamp) -> Result<(PathBuf, String, Timestamp), Box<dyn std::error::Error>> {
    let plaintext = auth::generate_token();
    let path = secret_dir.join(BREAK_GLASS_FILE);
    crate::write_secret_file(&path, &plaintext)?;
    let expires = now + ttl;
    db::insert_break_glass(
        conn,
        &auth::hash_token_fast(&plaintext),
        &auth::lookup_prefix(&plaintext),
        &clock::stored(now),
        &clock::stored(expires),
    )?;
    Ok((path, plaintext, expires))
}

/// Reads the settings a server refuses to start with. Nothing is touched. The
/// start itself reads them here too, so the two cannot differ. Returns the
/// provider's settings and what is only worth a warning.
pub fn read_settings(get: &dyn Fn(&str) -> Option<String>) -> Result<(crate::oidc::OidcConfig, Vec<String>), String> {
    let oidc = crate::oidc::config_from_lookup(get)?;
    crate::routes::passes::trusted_proxy(get("KOVAL_TRUSTED_PROXY").as_deref())?;
    if let Some(ip) = get("KOVAL_BIND").filter(|s| !s.is_empty()) {
        ip.parse::<std::net::IpAddr>().map_err(|_| {
            format!("koval-server: KOVAL_BIND is not an IP address: {ip}\nkoval-server: KOVAL_BIND nie jest adresem IP: {ip}")
        })?;
    }
    if get("KOVAL_ARTIFACTS_DIR").is_some_and(|d| d.is_empty()) {
        return Err("koval-server: KOVAL_ARTIFACTS_DIR must not be empty\nkoval-server: KOVAL_ARTIFACTS_DIR nie może być puste".into());
    }
    crate::messages::Settings::from_lookup(get)?;
    crate::logbook::Settings::from_lookup(get)?;
    crate::acts::panel_address(get)?;
    crate::mail::Settings::from_lookup(get).map_err(|e| {
        let english = koval_lang::Lang::ENGLISH;
        format!("koval-server: {}\nkoval-server: {}", e.show(english), e.show(koval_lang::Lang::find("pl").unwrap_or(english)))
    })?;
    let mut warnings = oidc.warnings.clone();
    if let Err(e) = crate::routes::install::resolve_server_url(None, get("KOVAL_PUBLIC_URL").as_deref()) {
        warnings.push(format!(
            "KOVAL_PUBLIC_URL: {e}. It is http(s)://host[:port]; until then the installer answers 400.\n\
             KOVAL_PUBLIC_URL to http(s)://host[:port]; do tego czasu instalator odpowiada 400."
        ));
    }
    warnings.extend(crate::factors::address_warning(get).map(|w| crate::rolefile::both(&w)));
    Ok((oidc, warnings))
}

/// `koval-server --check-config`: would this program start with these settings?
/// 0 yes, 1 no. It opens no database, no port and asks no provider.
pub fn check_config() -> i32 {
    match read_settings(&|k| std::env::var(k).ok()) {
        Ok((_, warnings)) => {
            warnings.iter().for_each(|w| eprintln!("{w}"));
            if let Err(e) = crate::advisories::check::Settings::from_env() {
                eprintln!("{e}");
                return 1;
            }
            println!("The settings are good.\nUstawienia są dobre.");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Opens the server's own database, never a new one: a token in a database
/// that no server reads would look like help and be none.
pub(crate) fn open_existing(path: &str) -> Result<rusqlite::Connection, Box<dyn std::error::Error>> {
    let no = |why: String| format!("KOVAL_DB={path}: {why}. Name the database of the running server (KOVAL_DB in its settings).\nKOVAL_DB={path}: to nie jest baza działającego serwera. Podaj tę z jego ustawień (KOVAL_DB).");
    // For writing, but never a new file: after a server that was killed while it
    // wrote, SQLite first takes the half change back, and cannot do that when
    // the file is opened for reading only.
    let is_ours = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|c| c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('tokens', 'jobs')", [], |r| r.get::<_, i64>(0)))
        .map_err(|e| no(e.to_string()))?;
    if is_ours != 2 {
        return Err(no("not a database of KOVAL".into()).into());
    }
    let conn = db::init_db(path)?;
    // So that what is done here has its line, also before the first start of
    // this version.
    crate::logbook::prepare(&conn)?;
    Ok(conn)
}

/// `server admin log check [FOLDER] [--head CLASS:SEQ:DIGEST]...`: are the
/// chains of the event log whole? Reads the folder of the settings or a copy,
/// writes nothing, takes no lock and needs no database. A head noted elsewhere
/// is what shows a cut or rewritten end. 0 whole, 1 broken or nothing to
/// check, 2 usage.
pub fn log_command(args: &[String], get: &dyn Fn(&str) -> Option<String>, out: &mut dyn std::io::Write) -> i32 {
    use koval_log::report;
    let lang = koval_lang::current();
    let usage = || {
        eprintln!("usage: server admin log check [FOLDER] [--head CLASS:SEQ:DIGEST]...");
        2
    };
    let mut args = args.iter();
    if args.next().map(String::as_str) != Some("check") {
        return usage();
    }
    let (mut folder, mut known) = (None, Vec::new());
    while let Some(a) = args.next() {
        if a == "--head" {
            let Some(head) = args.next().and_then(|v| report::parse_head(v)) else { return usage() };
            known.push(head);
        } else if folder.replace(PathBuf::from(a)).is_some() {
            return usage();
        }
    }
    let folder = match folder {
        Some(f) => f,
        None => match crate::logbook::Settings::from_lookup(get) {
            Ok(s) => s.dir,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        },
    };
    let report = match koval_log::check::check(&folder, &known) {
        Ok(r) => r,
        Err(e) => {
            let (at, why) = (report::shown(&folder), koval_lang::io(&e));
            eprintln!("{}", text!("{at} cannot be read: {why}", at = at, why = why).show(lang));
            return 1;
        }
    };
    for line in report::said(&folder, &report) {
        if writeln!(out, "{}", line.show(lang)).is_err() {
            return 1;
        }
    }
    i32::from(report::Verdict::of(&report) != report::Verdict::Whole)
}

/// Entry point for `server admin <args>`; returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    if let Some(code) = crate::emergency::run(args) {
        return code;
    }
    match args.first().map(|s| s.as_str()) {
        Some("break-glass") => {
            let mut ttl = secs(3600);
            let mut print = false;
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--ttl" => match it.next().map(|v| parse_ttl(v)) {
                        Some(Ok(d)) => ttl = d,
                        Some(Err(e)) => {
                            eprintln!("{e}");
                            return 2;
                        }
                        None => {
                            eprintln!("--ttl needs a value");
                            return 2;
                        }
                    },
                    "--print" => print = true,
                    other => {
                        eprintln!("unknown option '{other}'");
                        return 2;
                    }
                }
            }
            let db_path = match database() {
                Ok(db) => db,
                Err(e) => {
                    eprintln!("break-glass failed: {}", shown(&e.english()));
                    return 1;
                }
            };
            let secret_dir = db_path.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
            let result = as_the_service(&db_path).map_err(|t| t.english().into()).and_then(|()| open_existing(&db_path.to_string_lossy())).and_then(|conn| {
                let minutes = (ttl.as_secs() + 59) / 60;
                if !crate::emergency::ask_first("break-glass", "break-glass", "", &text!("The key is good for {minutes} minutes and lies in the file {file}.", minutes, file = secret_dir.join(BREAK_GLASS_FILE).display())).map_err(|t| t.show(koval_lang::current()))? {
                    return Err(text!("nothing was done").show(koval_lang::current()).into());
                }
                let tx = crate::acts::begin(&conn)?;
                let made = break_glass(&tx, &secret_dir, ttl, clock::now())?;
                crate::emergency::note(&tx, "break-glass", "break-glass", text!("A break-glass key was made: whoever has it is an administrator until {until}, without the identity provider.", until = clock::stored(made.2)))?;
                tx.commit()?;
                Ok(made)
            });
            match result {
                Ok((path, token, expires)) => {
                    println!("Break-glass admin token written to {} (mode 0600), valid until {}.", path.display(), clock::stored(expires));
                    if print {
                        println!("{token}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("break-glass failed: {}", shown(&e.to_string()));
                    1
                }
            }
        }
        Some("roles") => {
            let red = std::io::IsTerminal::is_terminal(&std::io::stdout());
            koval_lang::set(koval_lang::Lang::from_env());
            crate::rolefile::check_command(&args[1..], &|k| std::env::var(k).ok(), &mut std::io::stdout(), red)
        }
        Some("log") => {
            koval_lang::set(koval_lang::Lang::from_env());
            log_command(&args[1..], &|k| std::env::var(k).ok(), &mut std::io::stdout())
        }
        Some("factor") => {
            let [what, person, subject] = &args[1..] else { return usage() };
            if (what.as_str(), person.as_str()) != ("code", "--person") {
                return usage();
            }
            by_root(&|conn, service| {
                if !crate::emergency::ask_first("factor.code", subject, "", &text!("For the person with the number {subject} at the identity provider.", subject = crate::acts::act::quoted(subject)))? {
                    return Err(text!("nothing was done"));
                }
                crate::factors::code_by_root(conn, subject, service)
            })
        }
        Some("provenance-keys") => crate::provenance::admin(&args[1..]),
        _ => usage(),
    }
}

/// What stands in the database, and in errors of SQLite, belongs to the service:
/// on a terminal it is text and nothing else.
fn shown(s: &str) -> String {
    let plain: String = s.chars().map(|c| if c != '\n' && crate::passes::invisible(c) { '\u{fffd}' } else { c }).collect();
    koval_lang::plain::contained(&plain)
}

/// Whose rights to take on: nobody reads the service's files as root.
fn owner_to_become(me: u32, link: bool, owner: u32) -> Result<Option<u32>, Text> {
    match (me, owner) {
        (0, _) if link => Err(text!("KOVAL_DB is a link; name the file itself")),
        (0, 1..) => Ok(Some(owner)),
        _ => Ok(None),
    }
}

/// Before the database is opened: a command that was started as root goes on
/// as the user the database belongs to, for good. What it writes is then the
/// service's too.
pub(crate) fn as_the_service(db_path: &Path) -> Result<(), Text> {
    use std::os::unix::fs::MetadataExt as _;
    // What is not there is said by whoever opens it.
    let Ok(meta) = std::fs::symlink_metadata(db_path) else { return Ok(()) };
    // SAFETY: plain calls with values; null stands for no groups.
    unsafe {
        let Some(owner) = owner_to_become(libc::geteuid(), meta.file_type().is_symlink(), meta.uid())? else { return Ok(()) };
        if libc::setgroups(0, std::ptr::null()) != 0 || libc::setgid(meta.gid()) != 0 || libc::setuid(owner) != 0 || libc::geteuid() != owner {
            return Err(text!("this command cannot go on as the user the database belongs to: {why}", why = koval_lang::io(&std::io::Error::last_os_error())));
        }
    }
    Ok(())
}

/// Said before root looks for anything beside it.
pub(crate) fn is_no_link(db_path: &Path) -> Result<(), Text> {
    let link = std::fs::symlink_metadata(db_path).is_ok_and(|m| m.file_type().is_symlink());
    // SAFETY: cannot fail.
    owner_to_become(unsafe { libc::geteuid() }, link, 0).map(drop)
}

/// Where the installation keeps the settings of the service.
const SETTINGS_FILE: &str = "/etc/koval/server.env";

/// The database a command of root is about: `KOVAL_DB`, else the one in the
/// settings of the installed service, so that `sudo koval-server admin ...` is
/// enough; else `koval.db` here.
pub(crate) fn database() -> Result<PathBuf, Text> {
    match std::env::var_os("KOVAL_DB") {
        Some(db) if !db.is_empty() => Ok(db.into()),
        _ => installed_database(Path::new(SETTINGS_FILE), 0),
    }
}

/// `owner`: whose the file must be: a command of root goes by it.
fn installed_database(settings: &Path, owner: u32) -> Result<PathBuf, Text> {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(meta) = std::fs::metadata(settings) else { return Ok("koval.db".into()) };
    let path = settings.display();
    if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o022 != 0 {
        return Err(text!("{path} is not taken: others can write it. Name the database in KOVAL_DB", path));
    }
    let content = std::fs::read_to_string(settings).map_err(|e| text!("{path}: {why}. Type the command with sudo, or name the database in KOVAL_DB", path, why = koval_lang::io(&e)))?;
    // The last line counts, as for systemd.
    let db = content.lines().rev().find_map(|l| l.trim().strip_prefix("KOVAL_DB=")).map(|v| v.trim().trim_matches(['"', '\'']).to_string());
    match db.map(PathBuf::from) {
        Some(db) if db.is_absolute() => Ok(db),
        _ => Err(text!("{path} does not say where the database is (KOVAL_DB with a whole path). Name it in KOVAL_DB", path)),
    }
}

/// What a command of root says, or why it did nothing.
type Said = Result<Vec<Text>, Text>;

/// A command of root on the server's own database, with its answer in the
/// language of who types it. The command is told whose the database is.
fn by_root(act: &dyn Fn(&rusqlite::Connection, u32) -> Said) -> i32 {
    koval_lang::set(koval_lang::Lang::from_env());
    match database().and_then(|db_path| as_the_service(&db_path).map(|()| db_path)).and_then(|db_path| open_existing(&db_path.to_string_lossy()).map(|c| (c, db_path)).map_err(|e| Text::verbatim(e.to_string()))).and_then(|(conn, db_path)| {
        let service = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&db_path).map_err(|e| koval_lang::io(&e))?);
        act(&conn, service)
    }) {
        Ok(said) => {
            said.iter().for_each(|t| println!("{}", shown(&t.show(koval_lang::current()))));
            0
        }
        Err(why) => {
            eprintln!("{}", shown(&why.show(koval_lang::current())));
            1
        }
    }
}

fn usage() -> i32 {
    eprintln!("usage: server admin break-glass [--ttl 1h] [--print]");
    eprintln!("       server admin factor code --person NUMBER");
    eprintln!("{}", crate::emergency::usage());
    eprintln!("       server admin roles check FILE");
    eprintln!("       server admin log check [FOLDER] [--head CLASS:SEQ:DIGEST]...");
    eprintln!("       server admin provenance-keys <generate|rotate|list|revoke <keyid>...> [--dir <directory>]");
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{AuthError, AuthSettings, Need};

    #[test]
    fn ttl_parsing() {
        assert_eq!(parse_ttl("1h").unwrap(), secs(3600));
        assert_eq!(parse_ttl("30m").unwrap(), secs(1800));
        assert!(parse_ttl("25h").is_err());
        assert!(parse_ttl("0m").is_err());
        assert!(parse_ttl("-5m").is_err());
        assert!(parse_ttl("abc").is_err());
        assert!(parse_ttl("1d").is_err());
        // extreme and non-ASCII input is refused, not a panic
        for s in ["9223372036854775807h", "-9223372036854775808m", "99999999999999999999s", "", "h", "1ż", "ż"] {
            assert!(parse_ttl(s).is_err(), "{s:?}");
        }
        assert_eq!(parse_ttl("86400s").unwrap(), secs(86400));
        assert!(parse_ttl("86401s").is_err());
    }

    #[test]
    fn break_glass_works_without_the_identity_provider_until_it_expires() {
        let conn = db::init_db(":memory:").unwrap();
        let dir = std::env::temp_dir().join(format!("koval-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = clock::now();
        let (path, token, expires) = break_glass(&conn, &dir, secs(3600), now).unwrap();
        assert_eq!(expires, now + secs(3600));
        // the secret is in a 0600 file, matching the returned token
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), token);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let oidc = AuthSettings::default();
        let t = auth::authenticate_request(&oidc, &conn, &token, now, 100, Need::Build).unwrap();
        assert!(db::is_token_admin(&conn, t.id).unwrap());
        // expired
        let later = now + secs(3600) + secs(1);
        assert_eq!(auth::authenticate_request(&oidc, &conn, &token, later, 100, Need::Build), Err(AuthError::InvalidToken));
        // a new break-glass revokes the previous one
        let (_, token2, _) = break_glass(&conn, &dir, secs(3600), now).unwrap();
        assert_eq!(auth::authenticate_request(&oidc, &conn, &token, now, 100, Need::Build), Err(AuthError::InvalidToken));
        assert!(auth::authenticate_request(&oidc, &conn, &token2, now, 100, Need::Build).is_ok());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn switching_old_tokens_off_leaves_break_glass_and_runs_twice() {
        let conn = db::init_db(":memory:").unwrap();
        let old = db::insert_token(&conn, "sha256$old", "old", &clock::now_stored()).unwrap();
        let person = db::upsert_oidc_principal(&conn, "sub", "oidc$0", "oidc:someone", &clock::now_stored(), false).unwrap();
        db::insert_break_glass(&conn, "sha256$bg", "bg", &clock::now_stored(), "9999-01-01T00:00:00+00:00").unwrap();
        assert_eq!(db::deactivate_api_tokens(&conn).unwrap(), 1);
        assert_eq!(db::deactivate_api_tokens(&conn).unwrap(), 0);
        assert!(!db::principal_is_active(&conn, old, clock::now()).unwrap());
        assert!(db::principal_is_active(&conn, person.id, clock::now()).unwrap());
        let shown = db::get_principal_records(&conn, clock::now()).unwrap();
        assert_eq!(shown.len(), 2, "{shown:?}");
    }

    #[test]
    fn only_a_database_of_koval_is_opened() {
        let dir = std::env::temp_dir().join(format!("koval-bg-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::write(path("empty.db"), "").unwrap();
        std::fs::write(path("text.db"), "no database at all, but long enough to be looked at as one").unwrap();
        rusqlite::Connection::open(path("other.db")).unwrap().execute_batch("CREATE TABLE notes (id INTEGER)").unwrap();
        for name in ["missing.db", "empty.db", "text.db", "other.db"] {
            let e = open_existing(&path(name)).unwrap_err().to_string();
            assert!(e.contains("KOVAL_DB") && e.contains(name), "{e}");
        }
        assert!(!dir.join("missing.db").exists());
        assert_eq!(std::fs::metadata(path("empty.db")).unwrap().len(), 0, "left as it was");
        drop(db::init_db(path("koval.db")).unwrap());
        assert!(open_existing(&path("koval.db")).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cli_rejects_bad_arguments() {
        assert_eq!(run(&[]), 2);
        assert_eq!(run(&["break-glass".into(), "--ttl".into(), "99h".into()]), 2);
        assert_eq!(run(&["break-glass".into(), "--bogus".into()]), 2);
    }

    #[test]
    fn root_goes_on_as_the_owner_of_the_database() {
        let become_ = |me, link, owner| owner_to_become(me, link, owner).map_err(|t| t.english().to_string());
        assert_eq!(become_(0, false, 997), Ok(Some(997)));
        assert!(become_(0, true, 997).is_err() && become_(0, true, 0).is_err(), "the service could point it anywhere");
        assert_eq!((become_(0, false, 0), become_(997, false, 997), become_(1000, true, 997)), (Ok(None), Ok(None), Ok(None)));
    }
}
