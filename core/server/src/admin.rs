//! Local administration commands: `server admin ...`.
//!
//! These run on the server host and open the database file directly; there is
//! no HTTP route for them, so they need local filesystem access.

use crate::clock::{self, secs, Duration, Timestamp};
use crate::{auth, db};
use koval_lang::Text;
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
    Ok((oidc, warnings))
}

/// `koval-server --check-config`: would this program start with these settings?
/// 0 yes, 1 no. It opens no database, no port and asks no provider.
pub fn check_config() -> i32 {
    match read_settings(&|k| std::env::var(k).ok()) {
        Ok((_, warnings)) => {
            warnings.iter().for_each(|w| eprintln!("{w}"));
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
    let is_ours = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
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
    use koval_lang::text;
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
            let Some(head) = args.next().and_then(|v| parse_head(v)) else { return usage() };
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
    // A name in a folder somebody else wrote may hold anything.
    let shown = |p: &Path| p.display().to_string().escape_debug().to_string();
    let at = shown(&folder);
    let report = match koval_log::check::check(&folder, &known) {
        Ok(r) => r,
        Err(e) => {
            let why = koval_lang::io(&e);
            eprintln!("{}", text!("{at} cannot be read: {why}", at = at, why = why).show(lang));
            return 1;
        }
    };
    let mut lines = 0;
    let mut said = Vec::new();
    for (class, chain) in koval_log::Class::ALL.into_iter().zip(&report.chains) {
        lines += chain.lines;
        let (name, count, anchored) = (class.name(), chain.lines, chain.anchored);
        let last = chain.head.as_ref().map_or(0, |h| h.seq);
        said.push(text!("{name}: {count} lines up to number {last}, confirmed by another record up to {anchored}", name = name, count = count, last = last, anchored = anchored).show(lang));
        if let Some(head) = &chain.head {
            said.push(format!("  --head {name}:{}:{}", head.seq, head.digest));
        }
        if let Some(by) = chain.start_recorded_by {
            said.push(text!("{name}: older lines were deleted, says line {by} of lasting", name = name, by = by).show(lang));
        }
    }
    for path in &report.unfinished {
        let file = shown(path);
        said.push(text!("{file} ends in half a line (normal while the server writes)", file = file).show(lang));
    }
    for b in &report.broken {
        let file = b.file.as_ref().map_or_else(String::new, |f| shown(f));
        let (class, problem, seq, line) = (b.class.map_or("?", |c| c.name()), format!("{:?}", b.problem), b.seq, b.line);
        said.push(text!("BROKEN: {class}, {problem}, expected number {seq}: {file} line {line}", class = class, problem = problem, seq = seq, file = file, line = line).show(lang));
    }
    let (code, verdict) = if !report.is_whole() {
        (1, text!("The log in {at} is NOT whole.", at = at))
    } else if lines == 0 {
        (1, text!("{at} holds no line of the event log: nothing was checked.", at = at))
    } else {
        (0, text!("The chains in {at} are whole. A change or a cut of the very last lines of a class shows only against another record.", at = at))
    };
    said.push(verdict.show(lang));
    for line in said {
        if writeln!(out, "{line}").is_err() {
            return 1;
        }
    }
    code
}

/// `lasting:12:sha384:…`
fn parse_head(s: &str) -> Option<(koval_log::Class, koval_log::record::Head)> {
    let (class, rest) = s.split_once(':')?;
    let (seq, digest) = rest.split_once(':')?;
    koval_log::event::Digest::parse(digest)?;
    Some((koval_log::Class::of_name(class)?, koval_log::record::Head { seq: seq.parse().ok()?, digest: digest.to_string() }))
}

/// Entry point for `server admin <args>`; returns the process exit code.
pub fn run(args: &[String]) -> i32 {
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
            let db_path = std::env::var("KOVAL_DB").unwrap_or_else(|_| "koval.db".to_string());
            let secret_dir = Path::new(&db_path).parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
            let result = open_existing(&db_path).and_then(|conn| break_glass(&conn, &secret_dir, ttl, clock::now()));
            match result {
                Ok((path, token, expires)) => {
                    println!("Break-glass admin token written to {} (mode 0600), valid until {}.", path.display(), clock::stored(expires));
                    if print {
                        println!("{token}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("break-glass failed: {e}");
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
            let get = |k: &str| std::env::var(k).ok();
            by_root(&|conn| {
                let issuer = crate::oidc::config_from_lookup(&get).map_err(Text::verbatim)?.issuer;
                crate::factors::code_by_root(conn, &crate::provenance::keys_dir(), &issuer, subject, &get)
            })
        }
        Some("account") => {
            let [what, id] = &args[1..] else { return usage() };
            if what != "unblock" {
                return usage();
            }
            by_root(&|conn| crate::factors::unblock_by_root(conn, id).map(|said| vec![said]))
        }
        Some("provenance-keys") => crate::provenance::admin(&args[1..]),
        _ => usage(),
    }
}

/// A command of root on the server's own database, with its answer in the
/// language of who types it.
fn by_root(act: &dyn Fn(&rusqlite::Connection) -> Result<Vec<Text>, Text>) -> i32 {
    koval_lang::set(koval_lang::Lang::from_env());
    let db_path = std::env::var("KOVAL_DB").unwrap_or_else(|_| "koval.db".to_string());
    match open_existing(&db_path).map_err(|e| Text::verbatim(e.to_string())).and_then(|conn| act(&conn)) {
        Ok(said) => {
            said.iter().for_each(|t| println!("{}", t.show(koval_lang::current())));
            0
        }
        Err(why) => {
            eprintln!("{}", why.show(koval_lang::current()));
            1
        }
    }
}

fn usage() -> i32 {
    eprintln!("usage: server admin break-glass [--ttl 1h] [--print]");
    eprintln!("       server admin factor code --person NUMBER");
    eprintln!("       server admin account unblock ACCOUNT");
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
}
