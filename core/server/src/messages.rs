//! The server's messages for whoever runs it: `journalctl -u koval`. The
//! evidence of who did what is another thing, the event log (`docs/log.md`).
//!
//! Everywhere else a message is a `tracing::info!`, `warn!` or `error!`; its
//! Polish goes beside it as the field `pl`, the job it is about as the field
//! `job` or by the span [`of_job`]. What is written, and how, is decided here
//! alone: every value may be a stranger's word, so the whole message is masked,
//! made one line and cut before it goes out.
//!
//! A command (`server admin ...`) and a helper process run some of the same
//! code. There a message is written as it is, until [`serve`] is called: what
//! they answer has one form that scripts read.

use crate::clock;
use koval_log::mask::Masker;
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock, RwLock};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::registry::LookupSpan;

/// The most characters of one message. The end of what cargo said fits.
const MAX: usize = 4000;
/// More is looked at, so that a secret at the edge does not leave its half.
const SLACK: usize = 1000;

pub const LEVEL: &str = "KOVAL_MESSAGES_LEVEL";
pub const FORMAT: &str = "KOVAL_MESSAGES_FORMAT";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    level: Level,
    json: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { level: Level::INFO, json: false }
    }
}

impl Settings {
    /// A value that is not one of the list is refused, never replaced. There is
    /// no `debug`: the server says nothing there, and what its libraries say
    /// there can hold the headers of a request.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let one_of = |name: &str, list: &[&str]| match get(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            None => Ok(None),
            Some(v) => list.iter().position(|l| *l == v).map(Some).ok_or_else(|| {
                format!("koval-server: {name} must be one of: {all}\nkoval-server: {name} musi być jednym z: {all}", all = list.join(", "))
            }),
        };
        Ok(Settings {
            level: one_of(LEVEL, &["error", "warn", "info"])?.map_or(Level::INFO, |n| [Level::ERROR, Level::WARN, Level::INFO][n]),
            json: one_of(FORMAT, &["text", "json"])? == Some(1),
        })
    }
}

/// How a serving server writes.
#[derive(Clone, Copy)]
struct Form {
    settings: Settings,
    /// The journal reads stderr: it knows the time itself, and takes the
    /// weight of a line from `<N>` at its start (sd-daemon(3)).
    journal: bool,
}

/// Empty in a command and in a helper process.
static SERVING: OnceLock<Form> = OnceLock::new();
/// The secrets the server knows. Never locked while a message is made.
static SECRETS: RwLock<Option<Arc<Masker>>> = RwLock::new(None);

fn masker() -> Arc<Masker> {
    SECRETS.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// The password of the mail server, read again: from now on it is masked in
/// every message. The event log masks it too, with a masker of its own.
pub fn learn_secrets() -> Option<String> {
    let text = std::fs::read_to_string(std::env::var_os("KOVAL_SMTP_PASSWORD_FILE")?).ok()?;
    let secret = text.trim_end_matches(['\n', '\r']).to_string();
    let mut known = SECRETS.write().unwrap_or_else(|e| e.into_inner());
    Arc::make_mut(known.get_or_insert_default()).learn(&secret);
    Some(secret)
}

/// The first thing `main` does.
pub fn start() {
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(Messages { serving: &SERVING, out: to_stderr })).expect("it is set once");
}

/// From here on this process is the server. A panic becomes a message too.
pub fn serve(settings: Settings) {
    learn_secrets();
    SERVING.set(Form { settings, journal: is_the_journal(std::env::var("JOURNAL_STREAM").ok()) }).ok();
    // What is let through was decided for a command until now.
    tracing::callsite::rebuild_interest_cache();
    std::panic::set_hook(Box::new(|p| {
        thread_local!(static IN_HOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        // A panic while this one is told: the words could be why.
        if IN_HOOK.try_with(|i| i.replace(true)).unwrap_or(true) {
            return to_stderr("a panic could not be told whole\n");
        }
        let (thread, at) = (std::thread::current(), p.location().map(|l| l.to_string()).unwrap_or_default());
        tracing::error!("thread '{}' panicked at {at}: {}", thread.name().unwrap_or("<unnamed>"), p.payload_as_str().unwrap_or("no text"));
        let trace = std::backtrace::Backtrace::capture();
        if trace.status() == std::backtrace::BacktraceStatus::Captured {
            report(Level::ERROR, &trace.to_string());
        }
        IN_HOOK.try_with(|i| i.set(false)).ok();
    }));
}

/// Whether stderr is the stream that `JOURNAL_STREAM` names (systemd.exec(5)):
/// the variable is also inherited by what writes somewhere else.
#[expect(clippy::disallowed_methods, reason = "only asks where stderr leads")]
fn is_the_journal(stream: Option<String>) -> bool {
    use std::os::fd::AsFd as _;
    use std::os::unix::fs::MetadataExt as _;
    let is = || -> Option<bool> {
        let meta = std::fs::File::from(std::io::stderr().as_fd().try_clone_to_owned().ok()?).metadata().ok()?;
        Some(stream? == format!("{}:{}", meta.dev(), meta.ino()))
    };
    is().unwrap_or(false)
}

/// A text of several lines, each a message of its own. Only for words of the
/// server whose values are root's (settings, the role file) or already clean: a
/// line end in a stranger's word would begin a message.
pub fn report(level: Level, text: &str) {
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match level {
            Level::ERROR => tracing::error!("{line}"),
            Level::WARN => tracing::warn!("{line}"),
            _ => tracing::info!("{line}"),
        }
    }
}

/// What changed in the role file, or why it was not taken: [`report`], without a
/// look for the shapes of secrets. The file holds none, and a program in it may
/// be called `ci-token`: `service ci-token: removed` must stay whole.
pub fn report_roles(level: Level, text: &str) {
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match level {
            Level::ERROR => tracing::error!(names_only = true, "{line}"),
            _ => tracing::warn!(names_only = true, "{line}"),
        }
    }
}

/// While this is entered, every message of the thread names the job.
pub fn of_job(id: &str) -> tracing::Span {
    // At this level it is there whatever `KOVAL_MESSAGES_LEVEL` says.
    tracing::error_span!("job", job = %id)
}

/// One event, as it was given.
#[derive(Default)]
struct Said {
    message: String,
    polish: Option<String>,
    job: Option<String>,
    /// Only the secrets that the server knows are masked.
    names_only: bool,
}

impl Visit for Said {
    fn record_bool(&mut self, field: &Field, value: bool) {
        match field.name() {
            "names_only" => self.names_only = value,
            name => self.add(name, value.to_string()),
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.add(field.name(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.add(field.name(), value.to_string());
    }
}

impl Said {
    fn add(&mut self, name: &str, value: String) {
        match name {
            "message" => self.message.insert_str(0, &value),
            "pl" => self.polish = Some(value),
            // A webhook that is not about a job has none.
            "job" => self.job = Some(value).filter(|j| !j.is_empty()),
            // Only libraries have others.
            _ => write!(self.message, " {name}={value}").expect("a String"),
        }
    }
}

struct JobOfSpan(String);

struct Messages {
    serving: &'static OnceLock<Form>,
    out: fn(&str),
}

/// Nobody is there to be told that it failed.
#[expect(clippy::disallowed_methods, reason = "the one place where a message goes out")]
fn to_stderr(lines: &str) {
    use std::io::Write as _;
    let _ = std::io::stderr().lock().write_all(lines.as_bytes());
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Messages {
    /// Libraries are heard from `warn` on, and never in a command.
    fn enabled(&self, meta: &Metadata<'_>, _: Context<'_, S>) -> bool {
        let ours = meta.target().split("::").next() == Some(env!("CARGO_CRATE_NAME"));
        match self.serving.get() {
            _ if meta.is_span() => ours,
            None => ours && *meta.level() <= Level::INFO,
            Some(form) => *meta.level() <= if ours { form.settings.level } else { form.settings.level.min(Level::WARN) },
        }
    }

    fn on_new_span(&self, attrs: &tracing::span::Attributes<'_>, id: &tracing::span::Id, ctx: Context<'_, S>) {
        let mut said = Said::default();
        attrs.record(&mut said);
        if let (Some(job), Some(span)) = (said.job, ctx.span(id)) {
            span.extensions_mut().insert(JobOfSpan(job));
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut said = Said::default();
        event.record(&mut said);
        if said.job.is_none() {
            said.job = ctx.event_scope(event).and_then(|mut s| s.find_map(|s| s.extensions().get::<JobOfSpan>().map(|j| j.0.clone())));
        }
        let lines = match self.serving.get() {
            Some(form) => written(form, *event.metadata().level(), &said, &masker(), clock::now()),
            None => as_it_is(&said),
        };
        // In one piece, so that two threads do not mix.
        (self.out)(&lines);
    }
}

fn as_it_is(said: &Said) -> String {
    let job = said.job.as_ref().map(|j| format!("job {j}: ")).unwrap_or_default();
    [Some(&said.message), said.polish.as_ref()].into_iter().flatten().map(|t| format!("{job}{t}\n")).collect()
}

/// Masked, one line, at most [`MAX`] characters, without what controls a
/// terminal or turns its neighbours round.
fn clean(text: &str, mask: &dyn Fn(&str) -> String) -> String {
    // First as a whole: a secret can be broken over lines.
    let masked = mask(text);
    let parts: Vec<&str> = masked.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect();
    let line = koval_plugin_format::text::clean_line(&parts.join(" | "), MAX + SLACK);
    // Cleaning may join what was apart.
    let line = mask(&line);
    let mut out: String = line.chars().take(MAX).collect();
    if out.len() < line.len() {
        out.pop();
        out.push('…');
    }
    koval_lang::plain::contained(&out)
}

fn written(form: &Form, level: Level, said: &Said, secrets: &Masker, now: clock::Timestamp) -> String {
    let mask = |t: &str| if said.names_only { secrets.line(t) } else { secrets.text(t) };
    let clean = |t: &String| clean(t, &mask);
    let (message, polish, job) = (clean(&said.message), said.polish.as_ref().map(clean), said.job.as_ref().map(clean));
    // The numbers of syslog(3).
    let weight = match level {
        _ if !form.journal => "",
        Level::ERROR => "<3>",
        Level::WARN => "<4>",
        _ => "<6>",
    };
    let time = clock::millis_z(now);
    if form.settings.json {
        let mut line = serde_json::json!({ "time": time, "level": level.as_str().to_ascii_lowercase(), "message": message });
        for (name, value) in [("pl", polish), ("job", job)] {
            if let Some(value) = value {
                line[name] = value.into();
            }
        }
        return format!("{weight}{line}\n");
    }
    let time = if form.journal { String::new() } else { time + " " };
    let job = job.map(|j| format!("job {j}: ")).unwrap_or_default();
    [Some(message), polish].into_iter().flatten().map(|text| format!("{weight}{time}{level} {job}{text}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "koval_0123456789abcdef0123456789abcdef";

    fn form(journal: bool, json: bool) -> Form {
        Form { settings: Settings { level: Level::INFO, json }, journal }
    }

    fn at(form: Form, level: Level, said: &Said) -> String {
        written(&form, level, said, &Masker::default(), "2027-01-01T02:03:04.5Z".parse().unwrap())
    }

    #[test]
    fn a_line_for_the_journal_for_a_file_and_for_a_program() {
        let said = Said { message: "it is so".into(), polish: Some("tak jest".into()), job: Some("j1".into()), names_only: false };
        assert_eq!(at(form(true, false), Level::WARN, &said), "<4>WARN job j1: it is so\n<4>WARN job j1: tak jest\n");
        assert_eq!(at(form(false, false), Level::ERROR, &said), "2027-01-01T02:03:04.500Z ERROR job j1: it is so\n2027-01-01T02:03:04.500Z ERROR job j1: tak jest\n");
        let json = at(form(true, true), Level::INFO, &said);
        assert!(json.starts_with("<6>{") && json.matches('\n').count() == 1, "{json}");
        let v: serde_json::Value = serde_json::from_str(&json[3..]).unwrap();
        assert_eq!(v, serde_json::json!({"time": "2027-01-01T02:03:04.500Z", "level": "info", "message": "it is so", "pl": "tak jest", "job": "j1"}));
        let plain = Said { message: "x".into(), ..Said::default() };
        assert_eq!(at(form(true, false), Level::INFO, &plain), "<6>INFO x\n");
        assert_eq!(as_it_is(&said), "job j1: it is so\njob j1: tak jest\n");
    }

    /// Through `tracing` itself: first as a command, then as the server.
    #[test]
    fn the_job_is_named_and_libraries_are_heard_from_warnings_on() {
        static ON: OnceLock<Form> = OnceLock::new();
        static OUT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        fn keep(lines: &str) {
            OUT.lock().unwrap().push_str(lines);
        }
        fn all() -> String {
            tracing::info!(pl = "dwa", "one\n{}", "\u{1b}two");
            tracing::debug!("never");
            {
                let _job = of_job("j1").entered();
                tracing::warn!("in it");
                tracing::warn!(job = "j2", "of another");
            }
            tracing::warn!(job = "", "of none");
            tracing::debug!(target: "h2::codec", "authorization: {TOKEN}");
            tracing::info!(target: "hyper::proto", "headers");
            tracing::warn!(target: "axum::serve", error = "x\ny", "accept error");
            tracing::info!(target: "server_of_others", "not ours");
            std::mem::take(&mut *OUT.lock().unwrap())
        }
        tracing::subscriber::with_default(tracing_subscriber::registry().with(Messages { serving: &ON, out: keep }), || {
            assert_eq!(all(), "one\n\u{1b}two\ndwa\njob j1: in it\njob j2: of another\nof none\n");
            ON.set(form(true, false)).ok();
            tracing::callsite::rebuild_interest_cache();
            assert_eq!(all(), "<6>INFO one | \u{fffd}two\n<6>INFO dwa\n<4>WARN job j1: in it\n<4>WARN job j2: of another\n<4>WARN of none\n<4>WARN accept error error=x | y\n");
        });
    }

    /// Whatever a stranger wrote: one line, no secret, nothing that acts on a
    /// terminal, not longer than the limit, in every part and form.
    #[test]
    fn a_strangers_word_is_masked_and_cleaned() {
        let mut secrets = Masker::default();
        secrets.learn("hunter2-hunter2");
        let evil = format!("a\n<2>ERROR forged\r\n\u{1b}[31m\u{7}\u{9b}2J\u{202e}\u{2028}\u{200b}{TOKEN} Authorization: Bearer abc.def hunter2-hunter2 hunter2-\nhunter2 https://u:pass%20word@h/");
        for (journal, json) in [(true, false), (false, false), (true, true)] {
            let said = Said { message: evil.clone(), polish: Some(evil.clone()), job: Some(evil.clone()), names_only: false };
            let out = written(&form(journal, json), Level::WARN, &said, &secrets, clock::now());
            assert_eq!(out.matches('\n').count(), if json { 1 } else { 2 }, "{out:?}");
            assert!(!out.trim_end().chars().any(|c| c != '\n' && koval_lang::plain::invisible(c)), "{out:?}");
            for secret in [TOKEN, &TOKEN[10..24], "hunter2", "abc.def", "pass%20word"] {
                assert!(!out.contains(secret), "{secret}: {out:?}");
            }
            assert!(out.lines().all(|l| !l.starts_with("<2>")), "{out:?}");
        }
        let long = Said { message: "é".repeat(2 * MAX), ..Said::default() };
        let out = at(form(true, false), Level::WARN, &long);
        assert!(out.chars().count() <= MAX + 20 && out.ends_with("…\n"));
        // Words from the right turn nothing outside them.
        let right = Said { message: "\u{5d0}\u{5d1} 1".into(), ..Said::default() };
        assert_eq!(at(form(true, false), Level::INFO, &right), "<6>INFO \u{2068}\u{5d0}\u{5d1} 1\u{2069}\n");
    }

    /// The report on a role file: names in it may look like those of secrets.
    #[test]
    fn the_report_on_the_role_file_stays_whole() {
        let mut secrets = Masker::default();
        secrets.learn("hunter2-hunter2");
        let line = |message: &str, names_only| written(&form(true, false), Level::WARN, &Said { message: message.into(), names_only, ..Said::default() }, &secrets, clock::now());
        for l in ["! service ci-token: removed", "role file, line 3, field providers[0].client_secret: unknown field"] {
            assert_eq!(line(l, true), format!("<4>WARN {l}\n"));
            assert_ne!(line(l, false), format!("<4>WARN {l}\n"), "no reason for this way any more");
        }
        let out = line("person hunter2-hunter2\u{1b}\n: new", true);
        assert!(!out.contains("hunter2") && !out.contains('\u{1b}') && out.matches('\n').count() == 1, "{out:?}");
    }

    /// The masker looks for `pass: value` and the like: a sentence of ours that
    /// has this shape would lose a word. Every text of a message in the source,
    /// with a word in place of each value.
    #[test]
    fn no_sentence_of_ours_is_masked() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("messages.rs") {
                    out.push(p);
                }
            }
        }
        let mut all = Vec::new();
        files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        let mut looked_at = 0;
        for file in all {
            let code = std::fs::read_to_string(&file).unwrap();
            for start in ["tracing::info!(", "tracing::warn!(", "tracing::error!("] {
                for (i, _) in code.match_indices(start) {
                    let call = &code[i..];
                    let end = call.find(");\n").or_else(|| call.find("),\n")).unwrap_or_else(|| panic!("{}: a call without an end", file.display()));
                    for text in call[..end].split('"').skip(1).step_by(2) {
                        let mut said = String::new();
                        let mut value = false;
                        for c in text.chars() {
                            match c {
                                '{' => {
                                    value = true;
                                    said += "something";
                                }
                                '}' => value = false,
                                c if !value => said.push(c),
                                _ => {}
                            }
                        }
                        assert_eq!(Masker::default().text(&said), said, "{}", file.display());
                        looked_at += 1;
                    }
                }
            }
        }
        assert!(looked_at > 90, "only {looked_at} texts were found");
    }

    #[test]
    fn a_setting_that_is_not_of_the_list_is_refused() {
        let with = |k: &'static str, v: &'static str| Settings::from_lookup(&move |n| (n == k).then(|| v.to_string()));
        assert_eq!(with("", ""), Ok(Settings::default()));
        assert_eq!(with(LEVEL, " "), Ok(Settings::default()));
        assert_eq!(with(LEVEL, "warn"), Ok(Settings { level: Level::WARN, json: false }));
        assert_eq!(with(FORMAT, "json"), Ok(Settings { level: Level::INFO, json: true }));
        for (k, v) in [(LEVEL, "debug"), (LEVEL, "INFO"), (FORMAT, "xml")] {
            let e = with(k, v).unwrap_err();
            assert!(e.contains(k) && e.lines().count() == 2 && !e.contains(v), "{e}");
        }
    }
}
