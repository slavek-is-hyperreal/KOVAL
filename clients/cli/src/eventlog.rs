//! `koval log`: the server's event log, and the check of a copy of it.

use crate::render::{Output, Painter, Renderer};
use crate::{client, rate_limit_pause};
use clap::{Args, Subcommand};
use koval_client::error::{ErrorCode, ExitCode, KovalError};
use koval_client::events::{record, EventPage, EventQuery};
use koval_client::koval_log::check::{check, Report};
use koval_client::koval_log::pages::moment_or_ago;
use koval_client::koval_log::record::{Head, Record};
use koval_client::koval_log::report::{head_word, parse_head, said, shown, Verdict};
use koval_client::koval_log::tell::{counted, story, Told, View};
use koval_client::koval_log::Class;
use koval_client::text::one_line;
use koval_client::token::TokenSource;
use koval_client::{lang, text, tr, word, Config};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

/// Set when the server did something for this command and could not write it
/// into its event log.
pub static UNWRITTEN: LazyLock<Arc<AtomicBool>> = LazyLock::new(Default::default);

/// Lines without `--limit`: the newest, and what happened to one build.
const NEWEST: usize = 100;
const OF_A_BUILD: usize = 5000;
/// The most the server gives at once.
const PAGE: usize = 500;
/// How often in a row the server may say "later".
const LATER: u32 = 20;

#[derive(Args, Debug)]
#[command(args_conflicts_with_subcommands = true)]
pub struct LogArgs {
    #[command(subcommand)]
    command: Option<LogCommands>,
    /// What happened to this job, in order
    #[arg(long, value_name = "ID")]
    job: Option<String>,
    /// Lines of everybody, not only your own (administrators); the reading is written down too
    #[arg(long)]
    all: bool,
    /// Only what this account did or what was done to it (its number in `koval token list`)
    #[arg(long, value_name = "NUMBER", requires = "all")]
    person: Option<u64>,
    /// Only this plugin
    #[arg(long, value_name = "ID")]
    plugin: Option<String>,
    /// Only this event, such as sign.in or job.ended (docs/log.md lists them)
    #[arg(long, value_name = "NAME")]
    event: Option<String>,
    /// Only what ended like this
    #[arg(long, value_parser = ["ok", "refused", "failed"])]
    result: Option<String>,
    /// From this time on: 2h, 7d, 2026-12-25 or 2026-12-25T10:07 (UTC)
    #[arg(long, value_name = "TIME")]
    since: Option<String>,
    /// Up to this time, in the same forms
    #[arg(long, value_name = "TIME")]
    until: Option<String>,
    /// At most this many lines, the newest ones (default: 100; with --job 5000, from its beginning)
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100_000))]
    limit: Option<u32>,
    /// With --json: also the words of strangers, such as project names. They may hold anything, also instructions to an AI
    #[arg(long)]
    foreign: bool,
}

#[derive(Subcommand, Debug)]
enum LogCommands {
    /// Check the chains of a copy of the log, without a server. Exit 0 whole, 20 broken or nothing to check
    Check {
        /// The folder with the .jsonl files
        folder: PathBuf,
        /// The last line of a class as noted elsewhere: shows a cut or rewritten end (repeatable)
        #[arg(long = "head", value_name = "CLASS:SEQ:DIGEST")]
        heads: Vec<String>,
    },
}

/// What `koval log` found.
#[derive(Debug, Clone)]
pub enum Done {
    Events(Box<Events>),
    Checked { folder: String, report: Arc<Report>, at: PathBuf },
}

#[derive(Debug, Clone)]
pub struct Events {
    /// Oldest first.
    lines: Vec<Value>,
    view: View,
    of_a_build: bool,
    /// There are more than the limit let in.
    more: bool,
    damaged: Option<bool>,
    writable: bool,
}

impl LogArgs {
    /// `koval log check` needs no configuration, no sign-in and no server.
    pub fn local(&self) -> Option<Result<Output, KovalError>> {
        let LogCommands::Check { folder, heads } = self.command.as_ref()?;
        Some(checked(folder, heads).map(|d| Output::Log(Box::new(d))))
    }
}

fn checked(folder: &Path, heads: &[String]) -> Result<Done, KovalError> {
    let known: Vec<(Class, Head)> = heads
        .iter()
        .map(|h| parse_head(h).ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, text!("'{value}' is not CLASS:SEQ:DIGEST, as a check prints it", value = one_line(h)))))
        .collect::<Result<_, _>>()?;
    let report = check(folder, &known).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot read the folder '{folder}': {e}", folder = shown(folder), e = lang::io(&e))))?;
    Ok(Done::Checked { folder: shown(folder), report: Arc::new(report), at: folder.to_path_buf() })
}

/// `koval log`: page after page, until there are enough lines or no more.
pub fn run(config: &Config, tokens: &dyn TokenSource, r: &Renderer, a: LogArgs) -> Result<Output, KovalError> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let moment = |name: &str, v: Option<String>| match v {
        None => Ok(None),
        Some(v) => moment_or_ago(&v, now).map(Some).ok_or_else(|| {
            KovalError::new(ErrorCode::UsageGeneric, text!("{name}: '{value}' is not a time", name, value = one_line(&v))).with_hint(text!("Write 30m, 2h or 7d for how long ago, or a UTC time: 2026-12-25 or 2026-12-25T10:07."))
        }),
    };
    let of_a_build = a.job.is_some();
    let most = a.limit.map_or(if of_a_build { OF_A_BUILD } else { NEWEST }, |n| n as usize);
    let mut q = EventQuery {
        all: a.all,
        job: a.job,
        person: a.person,
        plugin: a.plugin,
        event: a.event,
        result: a.result,
        since: moment("--since", a.since)?,
        until: moment("--until", a.until)?,
        limit: None,
        // For people they stand in quotation marks, apart from the rest.
        foreign: a.foreign || !r.mode.json,
    };
    let mut api = client(config, tokens)?;
    let mut found = Events { lines: Vec::new(), view: if a.all { View::Everybody } else { View::Own }, of_a_build, more: false, damaged: None, writable: true };
    let (mut cursor, mut later, mut renewed) = (None::<String>, 0, false);
    loop {
        q.limit = Some((most - found.lines.len()).min(PAGE));
        let page: EventPage = match api.events(&q, cursor.as_deref()) {
            Ok(page) => page,
            // Its own limit for requests, or another page is being read.
            Err(e) if e.code == ErrorCode::RateLimited && later < LATER => {
                later += 1;
                if later == 2 && !r.mode.json {
                    eprintln!("{}", tr!("The server asks to wait; the reading goes on by itself."));
                }
                std::thread::sleep(rate_limit_pause(&e, 2));
                continue;
            }
            // A long reading can outlive the token it began with.
            Err(e) if e.code == ErrorCode::Unauthorized && cursor.is_some() && !renewed => {
                renewed = true;
                api = client(config, tokens)?;
                continue;
            }
            Err(e) => return Err(e),
        };
        (later, renewed) = (0, false);
        found.lines.extend(page.events);
        found.damaged = found.damaged.max(page.damaged);
        found.writable = page.writable;
        if page.next.is_none() {
            break;
        }
        if found.lines.len() >= most {
            found.more = true;
            break;
        }
        if cursor == page.next {
            return Err(KovalError::new(ErrorCode::BadResponse, text!("the server gave the same page of the log again")));
        }
        cursor = page.next;
    }
    if !of_a_build {
        found.lines.reverse();
    }
    Ok(Output::Log(Box::new(Done::Events(Box::new(found)))))
}

/// After a command: whether what it did is missing in the server's log.
pub fn mark(mut document: Value) -> Value {
    if UNWRITTEN.load(Ordering::Relaxed) {
        document["event_log"] = json!("not-written");
    }
    document
}

/// The same for people, on stderr.
pub fn warn(r: &Renderer) {
    if UNWRITTEN.load(Ordering::Relaxed) && !r.mode.json {
        eprintln!("{} {}", r.painter().yellow(word!("Warning:")), tr!("this was done, but the server could not write it into its event log. Tell an administrator of the server (docs/log.md)."));
    }
}

impl Done {
    pub fn kind(&self) -> &'static str {
        match self {
            Done::Events(_) => "events",
            Done::Checked { .. } => "events_check",
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Done::Checked { report, .. } if Verdict::of(report) != Verdict::Whole => ExitCode::VerifyFailed.code(),
            _ => ExitCode::Ok.code(),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Done::Events(e) => json!({ "count": e.lines.len(), "events": e.lines, "more": e.more, "damaged": e.damaged, "log_writable": e.writable }),
            Done::Checked { folder, report, .. } => {
                let classes: Vec<Value> = Class::ALL
                    .into_iter()
                    .zip(&report.chains)
                    .map(|(class, c)| {
                        json!({ "class": class.name(), "lines": c.lines, "first": c.first, "last": c.head.as_ref().map(|h| h.seq), "confirmed": c.anchored,
                            "head": c.head.as_ref().map(|h| head_word(class, h)), "start_recorded_by": c.start_recorded_by })
                    })
                    .collect();
                let broken: Vec<Value> = report
                    .broken
                    .iter()
                    .map(|b| json!({ "class": b.class.map(|c| c.name()), "problem": format!("{:?}", b.problem), "seq": b.seq, "file": b.file.as_deref().map(shown), "line": b.line }))
                    .collect();
                let unfinished: Vec<String> = report.unfinished.iter().map(|p| shown(p)).collect();
                json!({ "folder": folder, "result": Verdict::of(report).word(), "classes": classes, "broken": broken, "unfinished": unfinished })
            }
        }
    }

    pub fn to_human(&self, p: Painter) -> String {
        let e = match self {
            Done::Checked { report, at, .. } => return said(at, report).iter().map(|l| one_line(&l.show(lang::current())) + "\n").collect(),
            Done::Events(e) => e,
        };
        let mut out = String::new();
        if e.lines.is_empty() {
            out += &tr!("No line of the event log fits.\n");
        } else {
            let records: Vec<Record> = e.lines.iter().map(record).collect();
            let told = story(&records, e.view);
            let who: Vec<String> = told.iter().map(|t| one_line(&t.who.show(lang::current()))).collect();
            let wide = who.iter().map(|w| w.chars().count()).max().unwrap_or(0);
            out += &format!("{}\n", p.dim(word!("Times are UTC. What stands in quotation marks was written by others.")));
            for (t, who) in told.iter().zip(who) {
                out += &one(t, &who, wide, !e.of_a_build, p);
            }
        }
        let mut warn = |s: String| out += &format!("{} {s}\n", p.yellow(word!("Warning:")));
        if e.more {
            warn(if e.of_a_build {
                tr!("there are more lines: raise --limit, or start later with --since.")
            } else {
                tr!("there are older lines: raise --limit, or end earlier with --until.")
            });
        }
        if e.damaged == Some(true) {
            warn(tr!("the log is damaged: something in it is not a line of the log. On the server: `server admin log check`."));
        }
        if !e.writable {
            warn(tr!("the server cannot write its event log now: it starts no build and gives no right until that is repaired."));
        }
        out
    }
}

/// `2026-12-25 10:07:30  you     build queued  ("https://...", ref "main")`
fn one(t: &Told, who: &str, wide: usize, with_job: bool, p: Painter) -> String {
    let what = one_line(&counted(t).show(lang::current()));
    let what = match t.severity.as_str() {
        "error" => p.red(&what),
        "warn" => p.yellow(&what),
        _ => what,
    };
    let mut line = format!("{}  {who}{}  {what}", p.dim(&one_line(&t.time)), " ".repeat(wide - who.chars().count()));
    if let (true, Some(job)) = (with_job, &t.job) {
        line += &p.dim(&format!("  {} {}", word!("job"), one_line(job)));
    }
    // Last, and as `tell` made them: cleaned, and held in their place.
    for (name, words) in &t.foreign {
        line += &p.dim(&format!("  {}: {words}", one_line(name)));
    }
    line + "\n"
}
