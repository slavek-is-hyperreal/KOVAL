//! The emergency way: what root can do on the server itself, without the
//! panel, the identity provider and a factor (`docs/emergency.md`).
//!
//! | File | Holds |
//! |---|---|
//! | [`mod@self`] | the commands `server admin publisher`, `plugin`, `policy`, `account`, `record` |
//! | [`release`] | `server admin release`: what a list of digests lets in, without a person |
//! | [`danger`] | the red frame; its words are in `danger.json`, for the page too |
//! | [`terminal`] | the question to the person |
//! | [`serve`] | what can be asked, and who does it |
//! | [`door`] | the socket of the server that runs |
//! | [`stopped`] | the same without a server |
//!
//! **One writer.** While a server runs, it does the act itself; else the
//! command does, under the server's lock. The acts, their texts and their
//! transaction are those of `crate::acts`; nothing here knows what they do.
//!
//! **Rights.** The command starts as root. It opens what root has named on the
//! command line, the terminal and the connection, and then gives up root for
//! good, before it reads a byte of what the service has written.

pub mod danger;
pub mod door;
pub mod release;
pub mod serve;
pub mod stopped;
mod terminal;

use crate::acts::act::Line;
use crate::acts::root::{Order, Origin, Shown, Told};
use door::{Found, Talk};
use crate::panel_key::{self, PanelKey};
use koval_lang::{current, text, Lang, Text};
use koval_plugin_format::publisher::{Publisher, MAX_FILE};
use serde_json::{json, Map, Value};
use serve::{Answer, Request};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use terminal::Terminal;

/// How long a server that starts may take until it opens its door.
const STARTS: Duration = Duration::from_secs(10);
/// How often a word may be typed, or a text may come out differently.
const TRIES: usize = 5;

/// How a command ends, beside [`Ok`].
#[derive(Debug)]
pub enum End {
    /// Exit code 1.
    NotDone(Text),
    /// Exit code 2.
    Usage(Text),
    /// Exit code 3: whoever asked has to look.
    NotKnown(Text),
    /// Exit code 0: only the frame was asked for.
    Shown,
}

impl From<Text> for End {
    fn from(t: Text) -> End {
        End::NotDone(t)
    }
}

type Done = Result<(), End>;

/// Exit code for "it is not known whether it was done".
pub const NOT_KNOWN: i32 = 3;

pub fn usage() -> &'static str {
    "       server admin publisher add FILE | replace FILE | renew ID FILE | revoke ID
       server admin plugin list | import FILE | throw-away ID | disable ID
       server admin plugin authorize ID [--grant ACTION=ROLE]... | block ID --reason TEXT | remove ID
       server admin policy [--language ID]... [--scanner ID]... [--every-file-scanned] | --none
       server admin account block ACCOUNT | unblock ACCOUNT
       server admin panel key FILE | --none
       server admin release LIST --from FOLDER
       server admin record
       Dangerous ones show a red frame and ask. --show: only the frame. --digest DIGEST: no question, if this is exactly what is shown.
       ID: the id of a plugin or its digest. What it is for: docs/emergency.md"
}

/// `None`: no command of this module.
#[expect(clippy::print_stderr, reason = "the answer of a command")]
pub fn run(args: &[String]) -> Option<i32> {
    sudo_once();
    started_as_root();
    let first = args.first()?.as_str();
    if !["publisher", "plugin", "policy", "account", "panel", "release", "record"].contains(&first) {
        return None;
    }
    koval_lang::set(Lang::from_env());
    let end = match Command::read(args) {
        Ok(command) => command.run(),
        Err(e) => Err(e),
    };
    let (code, why) = match end {
        Ok(()) | Err(End::Shown) => return Some(0),
        Err(End::NotDone(t)) => (1, t),
        Err(End::NotKnown(t)) => (NOT_KNOWN, t),
        Err(End::Usage(t)) => (2, t),
    };
    eprintln!("{}", danger::plain(&why.show(current())));
    Some(code)
}

/// What a dangerous command waits for.
#[derive(Debug, Clone, PartialEq)]
enum Yes {
    /// The word, at the terminal.
    Typed,
    /// Nothing: only show it.
    Show,
    Digest(String),
}

/// An act on one plugin, once its digest is known.
type OnPlugin = Box<dyn FnOnce(&str) -> Order>;

enum What {
    Order(Order),
    /// The id or digest that was typed, and the states in which such a plugin
    /// is meant, the likeliest first.
    Plugin(String, &'static [&'static [&'static str]], OnPlugin),
}

enum Command {
    /// `key`: of its box. `id`: for the command that undoes it.
    Act { key: &'static str, id: String, what: What, yes: Yes },
    List,
    Import(String),
    ThrowAway(String),
    Disable(String),
    Release { list: PathBuf, from: PathBuf },
    /// `None`: the panel has no key any more.
    PanelKey(Option<PanelKey>, Yes),
    Record,
}

fn usage_of(what: Text) -> End {
    End::Usage(what)
}

/// A file that root has named, read while the command is still root.
fn read_named(path: &Path, most: usize, links: Links) -> Result<Vec<u8>, End> {
    use std::io::Read as _;
    let failed = |e: std::io::Error| End::NotDone(text!("{path}: {why}", path = path.display(), why = koval_lang::io(&e)));
    let mut data = Vec::new();
    open_named(path, links)?.take(most as u64 + 1).read_to_end(&mut data).map_err(failed)?;
    if data.len() > most {
        return Err(End::NotDone(text!("{path} is too large", path = path.display())));
    }
    Ok(data)
}

fn text_file(path: &Path, links: Links) -> Result<String, End> {
    String::from_utf8(read_named(path, MAX_FILE, links)?).map_err(|_| End::NotDone(text!("{path} is no text (UTF-8)", path = path.display())))
}

/// Whether the last step of a path may be a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Links {
    /// Root has typed this very path.
    Follow,
    /// The name stands in a list, and the folder may be somebody else's: a link
    /// there would make root open, for others to read, what only root can.
    Refuse,
}

/// A plain file, opened while the command is still root.
fn open_named(path: &Path, links: Links) -> Result<File, End> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let failed = |e: std::io::Error| End::NotDone(text!("{path}: {why}", path = path.display(), why = koval_lang::io(&e)));
    let no_link = if links == Links::Refuse { libc::O_NOFOLLOW } else { 0 };
    let file = File::options().read(true).custom_flags(libc::O_NONBLOCK | no_link).open(path).map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(End::NotDone(text!("{path} is no plain file", path = path.display())));
    }
    Ok(file)
}

/// A publisher's file, and the id in it.
fn publisher_file(path: &str) -> Result<(String, String), End> {
    let file = text_file(Path::new(path), Links::Follow)?;
    let id = Publisher::parse(file.as_bytes()).map_err(|e| End::NotDone(e.text))?.id.clone();
    Ok((id, file))
}

fn order(act: &str, object: &str, values: Value) -> Order {
    Order { act: act.into(), object: object.into(), values }
}

/// The options of a command, and what stands between them.
#[derive(Default)]
struct Options {
    plain: Vec<String>,
    yes: Option<Yes>,
    grants: Map<String, Value>,
    reason: Option<String>,
    languages: Vec<String>,
    scanners: Vec<String>,
    every_file: bool,
    none: bool,
    from: Option<String>,
}

impl Options {
    fn read(args: &[String], known: &[&str]) -> Result<Options, End> {
        let mut o = Options::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if !a.starts_with("--") {
                o.plain.push(a.clone());
                continue;
            }
            if !known.contains(&a.as_str()) {
                return Err(usage_of(text!("unknown option {option}", option = a)));
            }
            let mut value = || it.next().cloned().ok_or_else(|| usage_of(text!("{option} needs a value", option = a)));
            match a.as_str() {
                "--show" if o.yes.is_none() => o.yes = Some(Yes::Show),
                "--digest" if o.yes.is_none() => o.yes = Some(Yes::Digest(value()?)),
                "--reason" => o.reason = Some(value()?),
                "--language" => o.languages.push(value()?),
                "--scanner" => o.scanners.push(value()?),
                "--every-file-scanned" => o.every_file = true,
                "--none" => o.none = true,
                "--from" => o.from = Some(value()?),
                "--grant" => {
                    let given = value()?;
                    let (action, role) = given.split_once('=').filter(|(a, r)| !a.is_empty() && !r.is_empty()).ok_or_else(|| usage_of(text!("--grant needs an action and a role, such as doctor.report.read=koval-read")))?;
                    let roles = o.grants.entry(action).or_insert_with(|| json!([]));
                    if let Some(roles) = roles.as_array_mut().filter(|r| !r.contains(&json!(role))) {
                        roles.push(json!(role));
                    }
                }
                _ => return Err(usage_of(text!("--show and --digest do not go together"))),
            }
        }
        Ok(o)
    }
}

const ASK: [&str; 2] = ["--show", "--digest"];

impl Command {
    fn read(args: &[String]) -> Result<Command, End> {
        let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
        let wrong = || usage_of(Text::verbatim(format!("usage:\n{}", usage())));
        let rest = |n: usize, more: &[&str]| Options::read(args.get(n..).unwrap_or_default(), more);
        let with = |more: &[&'static str]| [&ASK[..], more].concat();
        let act = |key, id: &str, order: Order, o: Options| Ok(Command::Act { key, id: id.into(), what: What::Order(order), yes: o.yes.unwrap_or(Yes::Typed) });
        // Of a plugin the word of the undoing command is what was typed.
        let on = |key, which: &str, states, yes: Option<Yes>, make: OnPlugin| Ok(Command::Act { key, id: which.into(), what: What::Plugin(which.into(), states, make), yes: yes.unwrap_or(Yes::Typed) });
        match words[..] {
            ["publisher", "add"] => {
                let o = rest(2, &ASK)?;
                let [file] = &o.plain[..] else { return Err(wrong()) };
                let (id, file) = publisher_file(file)?;
                act("publisher.add", &id, order("plugin.authorize", &id, json!({"do": "add_publisher", "file": file})), o)
            }
            ["publisher", "replace"] => {
                let o = rest(2, &ASK)?;
                let [file] = &o.plain[..] else { return Err(wrong()) };
                let (id, file) = publisher_file(file)?;
                act("publisher.replace", &id, order("plugin.authorize", &id, json!({"do": "replace_publisher", "file": file})), o)
            }
            ["publisher", "renew"] => {
                let o = rest(2, &ASK)?;
                let [id, file] = &o.plain[..] else { return Err(wrong()) };
                let id = id.clone();
                let signed = text_file(Path::new(file), Links::Follow)?;
                act("publisher.renew", &id, order("plugin.authorize", &id, json!({"do": "renew_publisher", "signed": signed})), o)
            }
            ["publisher", "revoke"] => {
                let o = rest(2, &ASK)?;
                let [id] = &o.plain[..] else { return Err(wrong()) };
                let id = id.clone();
                act("publisher.revoke", &id, order("plugin.remove", &id, json!({"do": "revoke_publisher"})), o)
            }
            ["plugin", "list"] if args.len() == 2 => Ok(Command::List),
            ["plugin", what @ ("import" | "disable" | "throw-away")] => {
                let o = rest(2, &[])?;
                let [one] = &o.plain[..] else { return Err(wrong()) };
                let one = one.clone();
                Ok(match what {
                    "import" => Command::Import(one),
                    "disable" => Command::Disable(one),
                    _ => Command::ThrowAway(one),
                })
            }
            ["plugin", "authorize"] => {
                let o = rest(2, &with(&["--grant"]))?;
                let [which] = &o.plain[..] else { return Err(wrong()) };
                let grants = Value::Object(o.grants);
                on("plugin.authorize", which, &[&["waiting"], &["disabled", "blocked", "enabled"]], o.yes, Box::new(move |d| order("plugin.authorize", d, json!({"do": "plugin", "grants": grants}))))
            }
            ["plugin", "block"] => {
                let o = rest(2, &with(&["--reason"]))?;
                let ([which], Some(reason)) = (&o.plain[..], o.reason) else { return Err(wrong()) };
                on("plugin.block", which, &[&["enabled"], &["waiting", "disabled"]], o.yes, Box::new(move |d| order("plugin.remove", d, json!({"do": "block", "reason": reason}))))
            }
            ["plugin", "remove"] => {
                let o = rest(2, &ASK)?;
                let [which] = &o.plain[..] else { return Err(wrong()) };
                on("plugin.remove", which, &[&["disabled", "blocked"], &["enabled"]], o.yes, Box::new(|d| order("plugin.remove", d, json!({"do": "remove"}))))
            }
            ["policy", ..] => {
                let o = rest(1, &with(&["--language", "--scanner", "--every-file-scanned", "--none"]))?;
                // It takes the place of the whole old one: an empty one is asked for by name.
                let empty = o.languages.is_empty() && o.scanners.is_empty() && !o.every_file;
                if !o.plain.is_empty() || empty != o.none {
                    return Err(wrong());
                }
                let policy = json!({"languages": o.languages, "scanners": o.scanners, "every_file_scanned": o.every_file});
                act("policy.write", "policy", order("policy.write", "policy", json!({"policy": policy})), o)
            }
            ["account", what @ ("block" | "unblock")] => {
                let o = rest(2, &ASK)?;
                let [id] = &o.plain[..] else { return Err(wrong()) };
                let id = id.clone();
                let (key, name) = if what == "block" { ("account.block", "admin.lock") } else { ("account.unblock", "rights.grant") };
                act(key, &id, order(name, &id, json!({})), o)
            }
            ["release", ..] => {
                let o = rest(1, &["--from"])?;
                let ([list], Some(from)) = (&o.plain[..], &o.from) else { return Err(wrong()) };
                Ok(Command::Release { list: list.into(), from: from.into() })
            }
            ["panel", "key"] => {
                let o = rest(2, &with(&["--none"]))?;
                match (&o.plain[..], o.none) {
                    ([file], false) => {
                        let file = String::from_utf8(read_named(Path::new(file), panel_key::MAX_FILE, Links::Follow)?).unwrap_or_default();
                        let key = PanelKey::of_file(&file)?;
                        Ok(Command::PanelKey(Some(key), o.yes.unwrap_or(Yes::Typed)))
                    }
                    ([], true) if o.yes.is_none() => Ok(Command::PanelKey(None, Yes::Typed)),
                    _ => Err(wrong()),
                }
            }
            ["record"] => Ok(Command::Record),
            _ => Err(wrong()),
        }
    }

    fn run(self) -> Done {
        let origin = Origin { sudo: sudo_once(), release: None };
        match self {
            Command::Act { key, id, what, yes } => {
                // While it is still root's: nobody else's terminal.
                let mut person = Person::here();
                let mut place = Place::find()?;
                let (order, own) = match what {
                    What::Order(order) => (order, None),
                    What::Plugin(which, states, make) => {
                        let row = plugin(&mut place, &which, states)?;
                        let digest = row["digest"].as_str().unwrap_or_default().to_string();
                        // The digest of a plugin says what it is, and nothing of
                        // what was decided about it before.
                        let first = row["state"] == "waiting" && row["consents"] == 0 && row["blocked_at"].is_null();
                        let own = (first || key != "plugin.authorize").then(|| digest.clone());
                        (make(&digest), own)
                    }
                };
                decide(&mut place, &mut person, key, &id, &order, own.as_deref(), yes, &origin)
            }
            Command::List => list(&mut Place::find()?),
            Command::Import(file) => {
                let package = Package::named(&file)?;
                let mut place = Place::find()?;
                let said = import(&mut place, package)?;
                say(&text!("Imported: {id} {version}, state: {state}. What KOVAL found in its files: {result}", id = said.id, version = said.version, state = state(&said.state), result = result(&said.result)));
                say(&text!("Digest: {digest}", digest = said.digest));
                if said.state == "waiting" {
                    say(&text!("It does nothing before it is authorized: server admin plugin authorize {id}", id = said.id));
                }
                Ok(())
            }
            Command::ThrowAway(which) => {
                let mut place = Place::find()?;
                let digest = digest_of(&plugin(&mut place, &which, &[&["waiting"]])?);
                done(place.ask(&Request::ThrowAway { digest })?)?;
                say(&text!("Thrown away."));
                Ok(())
            }
            Command::Disable(which) => {
                let mut place = Place::find()?;
                let digest = digest_of(&plugin(&mut place, &which, &[&["enabled"]])?);
                done(place.ask(&Request::Disable { digest, origin })?)?;
                say(&text!("Switched off. Builds that run now end with it; build its programs again if you do not trust it."));
                Ok(())
            }
            Command::Release { list, from } => release::run(&list, &from, origin),
            Command::PanelKey(key, yes) => {
                let mut person = Person::here();
                let mut place = Place::find()?;
                if let Some(key) = &key {
                    may_enter(&mut person, key, yes)?;
                }
                done(place.ask(&Request::PanelKey { key, origin })?)?;
                say(&text!("Done. Every administrator is shown it until they have seen it."));
                Ok(())
            }
            Command::Record => record(&mut Place::find()?),
        }
    }
}

#[expect(clippy::print_stdout, reason = "the answer of a command")]
fn say(t: &Text) {
    println!("{}", danger::plain(&t.show(current())));
}

fn in_words(line: &Line) -> &str {
    if Some(current()) == Lang::find("pl") { &line.pl } else { &line.en }
}

fn digest_of(row: &Value) -> String {
    row["digest"].as_str().unwrap_or_default().to_string()
}

/// `SUDO_USER`, when this is root: a claim.
fn sudo_name() -> Option<String> {
    // SAFETY: cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return None;
    }
    std::env::var("SUDO_USER").ok().filter(|n| !n.is_empty())
}

// ------------------------------------------------------------------ place

/// Where the act is done.
pub enum Place {
    Running(Talk),
    Stopped(PathBuf),
}

impl Place {
    /// Finds the server and gives up root.
    pub fn find() -> Result<Place, End> {
        let db = crate::admin::database()?;
        crate::admin::is_no_link(&db)?;
        let until = Instant::now() + STARTS;
        let mut stream = None;
        // What is not there is said by whoever opens it.
        if let Ok(owner) = door::owner(&db) {
            loop {
                match door::knock(&db, owner)? {
                    Found::Server(s) => stream = Some(s),
                    Found::Nobody if door::is_locked(&db) && Instant::now() < until => {
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                    Found::Nobody => {}
                }
                break;
            }
        }
        crate::admin::as_the_service(&db)?;
        match stream {
            Some(s) => Ok(Place::Running(Talk::begin(s, STARTS)?)),
            None if door::is_locked(&db) => Err(End::NotDone(text!("a server uses this database, but it does not listen to commands of root beside it ({path}): nothing was done. It is still starting, or it is older than this program (restart it), or it could not make the socket (its messages say why)", path = door::beside(&db).display()))),
            None => {
                // SAFETY: a plain call with a value. As the service: for nobody else.
                unsafe { libc::umask(0o077) };
                Ok(Place::Stopped(db))
            }
        }
    }

    pub fn ask(&mut self, request: &Request) -> Result<Answer, End> {
        let answer = match self {
            Place::Running(talk) => talk.ask(request).map_err(|(known, why)| if known { End::NotDone(why) } else { End::NotKnown(why) })?,
            Place::Stopped(db) => stopped::answer(db, request)?,
        };
        match answer {
            Answer::No { text, .. } => Err(End::NotDone(Text::verbatim(in_words(&text)))),
            Answer::Unknown { text } => Err(End::NotKnown(Text::verbatim(in_words(&text)))),
            other => Ok(other),
        }
    }

    fn import_folder(&self) -> Result<PathBuf, End> {
        Ok(match self {
            Place::Running(talk) => PathBuf::from(&talk.greeting.import),
            Place::Stopped(db) => stopped::import_folder(db)?.into(),
        })
    }
}

fn unexpected() -> End {
    End::NotKnown(text!("the server gave an answer that this program does not understand"))
}

fn done(answer: Answer) -> Done {
    if answer == (Answer::Done {}) { Ok(()) } else { Err(unexpected()) }
}

// --------------------------------------------------------------- the act

/// Who reads the frame: a person at a terminal, or whoever reads stderr.
pub struct Person(Option<Terminal>);

impl Person {
    pub fn here() -> Person {
        Person(Terminal::open())
    }

    pub fn is_there(&self) -> bool {
        self.0.is_some()
    }

    /// Shows the frame, or says that it cannot be seen whole.
    #[expect(clippy::print_stderr, reason = "the red frame, where there is no terminal")]
    pub fn show(&mut self, s: &danger::Subject) -> Result<(), Text> {
        let columns = self.0.as_ref().map_or(88, Terminal::columns);
        let red = self.0.is_some() && std::env::var_os("NO_COLOR").is_none() && std::env::var("TERM").is_ok_and(|t| t != "dumb");
        let Some(frame) = danger::frame(s, current(), columns, red) else {
            return Err(text!("nothing was done: the text of this act holds characters that cannot be seen, so nobody can say yes to it"));
        };
        match &mut self.0 {
            Some(t) => t.say(&frame).map_err(|e| text!("the terminal cannot be used: {why}", why = koval_lang::io(&e))),
            None => {
                eprint!("{frame}");
                Ok(())
            }
        }
    }

    /// Waits for the word. False: it was not typed, so nothing is done.
    pub fn types(&mut self, word: &str) -> Result<bool, Text> {
        let Some(t) = &mut self.0 else { return Ok(false) };
        for _ in 0..TRIES {
            let typed = t.ask("> ")?;
            if typed.is_empty() {
                return Ok(false);
            }
            if typed.split_whitespace().eq(word.split_whitespace()) {
                return Ok(true);
            }
            let _ = t.say(&(danger::plain(&text!("This is not {word}. Enter alone does nothing.", word).show(current())) + "\n"));
        }
        Ok(false)
    }
}

/// `own`: the digest of the plugin itself, where it is enough as a yes.
#[allow(clippy::too_many_arguments)]
fn decide(place: &mut Place, person: &mut Person, key: &str, id: &str, order: &Order, own: Option<&str>, yes: Yes, origin: &Origin) -> Done {
    let kind = danger::Kind::of(key).expect("a test looks for every key");
    let show = |place: &mut Place| match place.ask(&Request::Show { order: order.clone() })? {
        Answer::Shown { shown } => Ok(shown),
        _ => Err(unexpected()),
    };
    let mut shown: Shown = show(place)?;
    for _ in 0..TRIES {
        person.show(&danger::Subject { key, name: &shown.name, id, text: in_words(&shown.text) })?;
        match &yes {
            Yes::Show => {
                say(&text!("Nothing was done. The digest of what was shown: {digest}", digest = shown.digest));
                return Ok(());
            }
            Yes::Digest(d) if *d == shown.digest || own == Some(d) => {}
            Yes::Digest(_) => return Err(End::NotDone(text!("nothing was done: --digest names something else than what is shown. The digest of what is shown: {digest}", digest = shown.digest))),
            Yes::Typed if !person.is_there() => {
                return Err(End::NotDone(text!("nothing was done: there is no terminal to ask at. Read the text above. If all of it is right, type the same command with --digest {digest}", digest = shown.digest)));
            }
            Yes::Typed => {
                if !person.types(&kind.word(&shown.name))? {
                    return Err(End::NotDone(text!("nothing was done")));
                }
            }
        }
        match place.ask(&Request::Do { order: order.clone(), digest: shown.digest.clone(), origin: origin.clone() })? {
            Answer::Done {} => {
                say(&text!("Done. Every administrator is shown it until they have seen it."));
                return Ok(());
            }
            Answer::Changed { shown: now } => {
                if yes != Yes::Typed {
                    return Err(End::NotDone(text!("nothing was done: something changed meanwhile. The digest of what is shown now: {digest}", digest = now.digest)));
                }
                say(&text!("Something changed meanwhile. Nothing was done; this is the text now:"));
                shown = now;
            }
            _ => return Err(unexpected()),
        }
    }
    Err(End::NotDone(text!("nothing was done")))
}

/// Shows the frame for the panel's key, and asks. It is no act of the table:
/// the key opens nothing without a person's factor.
fn may_enter(person: &mut Person, key: &PanelKey, yes: Yes) -> Done {
    let (name, digest) = (key.name(), key.id().to_string());
    person.show(&danger::Subject { key: "panel.key", name: &name, id: "", text: &key.text().show(current()) })?;
    match yes {
        Yes::Digest(d) if d == digest => Ok(()),
        Yes::Typed if person.is_there() => {
            if person.types(&danger::Kind::of("panel.key").expect("a test looks for every key").word(&name))? { Ok(()) } else { Err(End::NotDone(text!("nothing was done"))) }
        }
        Yes::Typed => Err(End::NotDone(text!("nothing was done: there is no terminal to ask at. Read the text above. If all of it is right, type the same command with --digest {digest}", digest))),
        Yes::Digest(_) => Err(End::NotDone(text!("nothing was done: --digest names something else than what is shown. The digest of what is shown: {digest}", digest))),
        // Shown is all that was asked for, and nothing more happens.
        Yes::Show => {
            say(&text!("Nothing was done. The digest of what was shown: {digest}", digest));
            Err(End::Shown)
        }
    }
}

/// The frame for a command that is older than this module, and that others
/// call without a person: installers, scripts, the CI. Typed by root at a
/// terminal it asks for the word. Else the frame goes to stderr and the command
/// goes on as it always did: the wizard starts it as the service's user in the
/// person's terminal, after a question of its own. False: nobody said yes.
pub fn ask_first(key: &str, name: &str, id: &str, text: &Text) -> Result<bool, Text> {
    use std::io::IsTerminal as _;
    // A test keeps its language, and asks nobody.
    #[cfg(not(test))]
    koval_lang::set(Lang::from_env());
    let mut person = if !cfg!(test) && started_as_root() && std::io::stdin().is_terminal() { Person::here() } else { Person(None) };
    person.show(&danger::Subject { key, name, id, text: &text.show(current()) })?;
    Ok(!person.is_there() || person.types(&danger::Kind::of(key).expect("a test looks for every key").word(name))?)
}

/// Its record for every administrator, in the caller's transaction.
pub fn note(tx: &rusqlite::Connection, act: &str, name: &str, text: Text) -> Result<(), rusqlite::Error> {
    crate::acts::root::note(tx, act, name, &text.into(), &Origin { sudo: sudo_once(), release: None })
}

/// Also after root was given up: asked first in [`run`].
fn started_as_root() -> bool {
    static ROOT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY: cannot fail.
    *ROOT.get_or_init(|| unsafe { libc::geteuid() } == 0)
}

/// [`sudo_name`], also after root was given up.
fn sudo_once() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(sudo_name).clone()
}

// --------------------------------------------------------------- plugins

pub struct Listed {
    pub plugins: Vec<Value>,
    pub publishers: Vec<Value>,
    pub revoked: Vec<String>,
    pub policy: Value,
}

pub fn listed(place: &mut Place) -> Result<Listed, End> {
    match place.ask(&Request::Plugins {})? {
        Answer::Plugins { plugins, publishers, revoked, policy } => Ok(Listed { plugins, publishers, revoked, policy }),
        _ => Err(unexpected()),
    }
}

/// The one plugin that `which` means, by its digest or its id.
fn plugin(place: &mut Place, which: &str, states: &[&[&str]]) -> Result<Value, End> {
    let all = listed(place)?.plugins;
    if crate::plugins::store::is_digest(which) {
        return all.into_iter().find(|r| r["digest"] == which).ok_or_else(|| End::NotDone(text!("there is no plugin with this digest")));
    }
    let mine: Vec<Value> = all.into_iter().filter(|r| r["id"] == which).collect();
    for some in states {
        let fit: Vec<&Value> = mine.iter().filter(|r| some.iter().any(|s| r["state"] == *s)).collect();
        match fit[..] {
            [] => {}
            [one] => return Ok(one.clone()),
            _ => return Err(End::NotDone(text!("there are several versions of {which}; name one by its digest: server admin plugin list", which))),
        }
    }
    Err(End::NotDone(text!("there is no plugin {which} for which this is possible: server admin plugin list", which)))
}

fn state(word: &str) -> Text {
    match word {
        "waiting" => text!("waits for consent"),
        "enabled" => text!("in use"),
        "disabled" => text!("switched off"),
        "blocked" => text!("BLOCKED"),
        "removed" => text!("removed"),
        other => Text::verbatim(danger::plain(other)),
    }
}

fn result(word: &str) -> Text {
    match word {
        "error" => text!("ERRORS"),
        "incomplete" => text!("NOT ALL COULD BE JUDGED"),
        "warning" => text!("warnings"),
        "nothing_found" => text!("nothing found"),
        _ => text!("NOBODY HAS LOOKED"),
    }
}

#[expect(clippy::print_stdout, reason = "the answer of a command")]
fn list(place: &mut Place) -> Done {
    let all = listed(place)?;
    let word = |v: &Value, field: &str| danger::plain(v[field].as_str().unwrap_or("-"));
    for p in &all.publishers {
        say(&text!("Publisher: {id}, who calls themselves {name}", id = word(p, "id"), name = crate::acts::act::quoted(p["name"].as_str().unwrap_or(""))));
        for k in p["keys"].as_array().into_iter().flatten() {
            println!("    {}  {}  {}", word(k, "alg"), word(k, "status"), word(k, "keyid"));
        }
    }
    if all.publishers.is_empty() {
        say(&text!("The server believes no publisher, so it takes no plugin."));
    }
    for p in &all.plugins {
        println!("{} {}  {}  {}", word(p, "id"), word(p, "version"), state(p["state"].as_str().unwrap_or("-")).show(current()), word(p, "digest"));
    }
    say(&text!("Policy: {policy}", policy = all.policy.to_string()));
    Ok(())
}

#[expect(clippy::print_stdout, reason = "the answer of a command")]
fn record(place: &mut Place) -> Done {
    let mut before = None;
    let mut any = false;
    loop {
        let Answer::Record { acts } = place.ask(&Request::Record { before })? else { return Err(unexpected()) };
        let Some(last) = acts.last() else { break };
        before = Some(last.id);
        any = true;
        for a in &acts {
            println!("{}\n", heading(a));
            for l in in_words(&a.text).split('\n').filter(|l| !l.is_empty()) {
                println!("    {}", danger::plain(l));
            }
            println!();
        }
    }
    if !any {
        say(&text!("Root has done nothing here."));
    }
    Ok(())
}

fn heading(a: &Told) -> String {
    let when = crate::clock::Timestamp::from_second(a.at).map(crate::clock::stored).unwrap_or_default();
    let (act, name) = (danger::plain(&a.act), danger::plain(&a.name));
    danger::plain(
        &match (&a.release, &a.sudo) {
            (Some(release), _) => text!("{when}  {act}  {name}, by the list of the release {release}", when, act, name, release = crate::acts::act::quoted(release)),
            (None, Some(sudo)) => text!("{when}  {act}  {name}, by root on the server; sudo says {sudo} (a claim)", when, act, name, sudo = crate::acts::act::quoted(sudo)),
            (None, None) => text!("{when}  {act}  {name}, by root on the server", when, act, name),
        }
        .show(current()),
    )
}

/// A package for an import: a name in the server's folder, or a file of root's.
pub enum Package {
    There(String),
    /// Opened as root; copied as the service.
    Here(String, File),
}

impl Package {
    /// What has a slash is a path.
    pub fn named(file: &str) -> Result<Package, End> {
        if file.contains('/') { Package::at(Path::new(file), Links::Follow) } else { Ok(Package::There(file.into())) }
    }

    pub fn at(path: &Path, links: Links) -> Result<Package, End> {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| End::NotDone(text!("{path} is no name of a package", path = path.display())))?;
        Ok(Package::Here(name.into(), open_named(path, links)?))
    }
}

pub struct Imported {
    pub digest: String,
    pub id: String,
    pub version: String,
    pub state: String,
    pub result: String,
}

/// A copy that goes when the import has ended.
struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn import(place: &mut Place, package: Package) -> Result<Imported, End> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let (file, _copy) = match package {
        Package::There(name) => (name, None),
        Package::Here(name, mut from) => {
            let to = place.import_folder()?.join(&name);
            let failed = |e: std::io::Error| match e.kind() {
                std::io::ErrorKind::AlreadyExists => End::NotDone(text!("{path} is there already: give its name alone, or delete it", path = to.display())),
                _ => End::NotDone(text!("the package cannot be copied to {path}: {why}. For a server in a container: put it into its import folder and give its name alone", path = to.display(), why = koval_lang::io(&e))),
            };
            let mut file = File::options().write(true).create_new(true).mode(0o600).open(&to).map_err(failed)?;
            let copy = Copy(to.clone());
            std::io::copy(&mut from, &mut file).and_then(|_| file.sync_all()).map_err(failed)?;
            (name, Some(copy))
        }
    };
    match place.ask(&Request::Import { file })? {
        Answer::Imported { digest, id, version, state, result } => Ok(Imported { digest, id, version, state, result: result.unwrap_or_else(|| "-".into()) }),
        _ => Err(unexpected()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Command, End> {
        Command::read(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn each_command_has_its_box_and_an_act_of_the_table() {
        for args in [
            &["publisher", "revoke", "x"][..],
            &["plugin", "authorize", "x"],
            &["plugin", "block", "x", "--reason", "y"],
            &["plugin", "remove", "x"],
            &["policy", "--language", "c"],
            &["account", "block", "7"],
            &["account", "unblock", "7"],
        ] {
            let Ok(Command::Act { key, what, yes, .. }) = read(args) else { panic!("{args:?}") };
            let order = match what {
                What::Order(o) => o,
                What::Plugin(_, _, make) => make("sha384:00"),
            };
            assert!(danger::Kind::of(key).is_some(), "{key}");
            assert!(crate::rolemap::action(&order.act).is_some_and(|a| a.dangerous), "{}", order.act);
            assert_eq!(yes, Yes::Typed);
        }
        for key in ["publisher.add", "publisher.replace", "publisher.renew", "panel.key"] {
            assert!(danger::Kind::of(key).is_some(), "{key}");
        }
    }

    #[test]
    fn what_is_not_understood_does_nothing() {
        for args in [
            &["publisher"][..], &["publisher", "add"], &["plugin"], &["plugin", "authorize"], &["plugin", "authorize", "a", "b"], &["plugin", "block", "x"],
            &["plugin", "authorize", "x", "--yes"], &["plugin", "authorize", "x", "--grant", "a"], &["plugin", "authorize", "x", "--grant"], &["plugin", "authorize", "x", "--digest"],
            &["plugin", "authorize", "x", "--show", "--digest", "d"], &["plugin", "disable", "x", "--digest", "d"], &["policy"], &["policy", "x"], &["policy", "--none", "--language", "c"], &["account", "block"],
            &["release", "x"], &["record", "x"], &["plugin", "remove", "x", "--grant", "a=b"], &["panel"], &["panel", "key"], &["panel", "key", "--none", "x"], &["panel", "key", "--none", "--show"],
        ] {
            assert!(matches!(read(args), Err(End::Usage(_))), "{args:?}");
        }
        assert!(run(&["break-glass".into()]).is_none() && run(&[]).is_none());
    }

    #[test]
    fn grants_are_only_what_is_named() {
        let of = |args: &[&str]| match read(args) {
            Ok(Command::Act { what: What::Plugin(_, _, make), .. }) => make("d").values["grants"].clone(),
            _ => panic!(),
        };
        assert_eq!(of(&["plugin", "authorize", "x"]), json!({}));
        assert_eq!(of(&["plugin", "authorize", "x", "--grant", "a=r", "--grant", "a=s", "--grant", "a=r", "--grant", "b=r"]), json!({"a": ["r", "s"], "b": ["r"]}));
    }
}
