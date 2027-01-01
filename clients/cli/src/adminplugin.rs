//! `koval admin plugin`: the plugins of the server, for its administrators.
//!
//! Looking, importing, throwing away and switching off happen at once. The
//! rest is dangerous: this program only **asks** for it (`POST /acts`), and a
//! person approves it with `koval approve`. Names, sentences and paths of a plugin are
//! strangers' words.

use crate::render::{table, Output, Painter};
use clap::{Args, Subcommand};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang;
use koval_client::text::one_line;
use koval_client::{text, tr, word, ApiClient};
use koval_plugin_check::report::Item;
use koval_plugin_check::{is_error, say, COUNTED};
use koval_plugin_format::publisher::{Publisher, MAX_FILE};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Args, Debug)]
pub struct AdminArgs {
    #[command(subcommand)]
    pub command: AdminSubcommands,
}

#[derive(Subcommand, Debug)]
pub enum AdminSubcommands {
    /// The plugins on the server
    Plugin(AdminPluginArgs),
    /// Who asks for a role here, and the invitation passwords with which people may ask
    Access(crate::access::AdminAccessArgs),
    /// What root did on the server itself, past the administrators, and you have not seen yet
    Root {
        /// Everything, also what you have seen; the newest 100
        #[arg(long)]
        all: bool,
    },
    /// What happened that you have not looked at yet; how you are told of it is yours to choose
    Notices {
        #[command(subcommand)]
        command: Option<crate::notices::NoticeCommand>,
    },
}

#[derive(Args, Debug)]
pub struct AdminPluginArgs {
    #[command(subcommand)]
    pub command: AdminPluginSubcommands,
}

#[derive(Subcommand, Debug)]
pub enum AdminPluginSubcommands {
    /// Every plugin with its state, the publishers and the policy
    List,
    /// One plugin: what it asks for, what is new in it and what KOVAL found in its files
    Show {
        /// The digest, sha384:..., as `list` shows it
        digest: String,
    },
    /// Take a package from the import folder of the server. It gets no right by that; this can take minutes
    Import {
        /// The name of the file in that folder, not a path
        file: String,
    },
    /// Throw away a package that waits for consent
    ThrowAway { digest: String },
    /// Switch a plugin off at once: running builds end with it, new ones do not get it
    Disable { digest: String },
    /// Ask for consent to a plugin, also to switch it on again. A person approves it in KOVAL
    Authorize {
        digest: String,
        /// Let a role use an action of the plugin, such as doctor.report.read=koval-read (repeatable). What is not named here is not given
        #[arg(long, value_name = "ACTION=ROLE")]
        grant: Vec<String>,
    },
    /// Ask for a block: builds that use the plugin are stopped, its programs are held back. A person approves it in KOVAL
    Block {
        digest: String,
        /// Why, in one line; shown to whoever asks for one of its programs
        #[arg(long, value_name = "TEXT")]
        reason: String,
    },
    /// Ask for the removal of a plugin's files. A person approves it in KOVAL
    Remove { digest: String },
    /// Ask for a new policy in place of the whole old one. A person approves it in KOVAL
    Policy {
        /// A language, in the order in which they are asked (repeatable)
        #[arg(long, value_name = "ID")]
        language: Vec<String>,
        /// A scanner without which a build fails (repeatable)
        #[arg(long, value_name = "ID")]
        scanner: Vec<String>,
        /// A build fails when no scanner has read an executable file
        #[arg(long)]
        every_file_scanned: bool,
    },
    /// Whose plugins the server takes
    #[command(subcommand)]
    Publisher(PublisherSubcommands),
}

#[derive(Subcommand, Debug)]
pub enum PublisherSubcommands {
    /// Ask to believe a new publisher. Compare the key ids over a second way first
    Add {
        /// The publisher.json of the publisher
        file: PathBuf,
    },
    /// Ask to give a publisher new keys that no old key signed, after a theft
    Replace { file: PathBuf },
    /// Ask to take a new file that the publisher signed with the old keys
    Renew {
        /// The publisher's id
        id: String,
        /// The signed file
        file: PathBuf,
    },
    /// Ask to revoke a publisher for good: every plugin of theirs is blocked
    Revoke { id: String },
}

/// What a `koval admin plugin` command answers.
#[derive(Debug, Clone)]
pub enum Said {
    List(Value),
    Show(Value),
    Imported(Value),
    ThrownAway(String),
    Disabled(String),
}

fn usage(what: lang::Text) -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, what)
}

/// A digest goes into an address: only its exact form.
fn digest(d: &str) -> Result<&str, KovalError> {
    let good = d.strip_prefix("sha384:").is_some_and(|h| h.len() == 96 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    if good { Ok(d) } else { Err(usage(text!("a digest is sha384: and 96 hex digits, as koval admin plugin list shows it"))) }
}

fn read(path: &Path) -> Result<String, KovalError> {
    use std::io::Read as _;
    let failed = |e: std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("'{path}': {e}", path = one_line(&path.display().to_string()), e = lang::io(&e)));
    let mut data = String::new();
    std::fs::File::open(path).map_err(failed)?.take(MAX_FILE as u64 + 1).read_to_string(&mut data).map_err(failed)?;
    if data.len() > MAX_FILE {
        return Err(usage(text!("the publisher file is too large")));
    }
    Ok(data)
}

/// The file and the id that stands in it.
fn publisher(path: &Path) -> Result<(String, String), KovalError> {
    let file = read(path)?;
    let id = Publisher::parse(file.as_bytes()).map_err(|e| usage(e.text))?.id.clone();
    Ok((id, file))
}

/// `ACTION=ROLE`, several of one action together.
fn grants(given: &[String]) -> Result<Value, KovalError> {
    let mut all: Map<String, Value> = Map::new();
    for g in given {
        let (action, role) = g
            .split_once('=')
            .filter(|(a, r)| !a.is_empty() && !r.is_empty())
            .ok_or_else(|| usage(text!("--grant needs an action and a role, such as doctor.report.read=koval-read")))?;
        let roles = all.entry(action).or_insert_with(|| json!([]));
        if let Some(roles) = roles.as_array_mut().filter(|r| !r.contains(&json!(role))) {
            roles.push(json!(role));
        }
    }
    Ok(Value::Object(all))
}

pub fn run(api: ApiClient, command: AdminPluginSubcommands) -> Result<Output, KovalError> {
    use AdminPluginSubcommands::*;
    let ask = |act: &str, object: &str, values: Value| Ok(Output::ActAsked(api.ask_act(act, object, &values)?));
    match command {
        List => Ok(Said::List(api.admin_plugins()?).into()),
        Show { digest: d } => Ok(Said::Show(api.admin_plugin(digest(&d)?)?).into()),
        Import { file } => Ok(Said::Imported(api.import_plugin(&file)?).into()),
        ThrowAway { digest: d } => {
            api.throw_away_plugin(digest(&d)?)?;
            Ok(Said::ThrownAway(d).into())
        }
        Disable { digest: d } => {
            api.disable_plugin(digest(&d)?)?;
            Ok(Said::Disabled(d).into())
        }
        Authorize { digest: d, grant } => ask("plugin.authorize", digest(&d)?, json!({"do": "plugin", "grants": grants(&grant)?})),
        Block { digest: d, reason } => ask("plugin.remove", digest(&d)?, json!({"do": "block", "reason": reason})),
        Remove { digest: d } => ask("plugin.remove", digest(&d)?, json!({"do": "remove"})),
        Policy { language, scanner, every_file_scanned } => {
            ask("policy.write", "policy", json!({"policy": {"languages": language, "scanners": scanner, "every_file_scanned": every_file_scanned}}))
        }
        Publisher(PublisherSubcommands::Add { file }) => {
            let (id, file) = publisher(&file)?;
            ask("plugin.authorize", &id, json!({"do": "add_publisher", "file": file}))
        }
        Publisher(PublisherSubcommands::Replace { file }) => {
            let (id, file) = publisher(&file)?;
            ask("plugin.authorize", &id, json!({"do": "replace_publisher", "file": file}))
        }
        Publisher(PublisherSubcommands::Renew { id, file }) => ask("plugin.authorize", &id, json!({"do": "renew_publisher", "signed": read(&file)?})),
        Publisher(PublisherSubcommands::Revoke { id }) => ask("plugin.remove", &id, json!({"do": "revoke_publisher"})),
    }
}

impl From<Said> for Output {
    fn from(s: Said) -> Output {
        Output::AdminPlugin(Box::new(s))
    }
}

fn word_of<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or("")
}

fn items<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map_or(&[], Vec::as_slice)
}

fn list_of(v: &Value) -> String {
    let all: Vec<&str> = v.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if all.is_empty() { "-".into() } else { one_line(&all.join(", ")) }
}

fn state(s: &str) -> &str {
    match s {
        "waiting" => word!("waits for consent"),
        "enabled" => word!("in use"),
        "disabled" => word!("switched off"),
        "blocked" => word!("BLOCKED"),
        "removed" => word!("removed"),
        other => other,
    }
}

fn result(r: &str) -> &str {
    match r {
        "error" => word!("ERRORS"),
        "incomplete" => word!("NOT ALL COULD BE JUDGED"),
        "warning" => word!("warnings"),
        "nothing_found" => word!("nothing found"),
        _ => word!("NOBODY HAS LOOKED"),
    }
}

impl Said {
    pub fn kind(&self) -> &'static str {
        match self {
            Said::List(_) => "admin_plugins",
            Said::Show(_) => "admin_plugin",
            Said::Imported(_) => "admin_plugin_imported",
            Said::ThrownAway(_) => "admin_plugin_thrown_away",
            Said::Disabled(_) => "admin_plugin_disabled",
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            // The server's document; `schema` and `type` are written by the renderer.
            Said::List(v) | Said::Show(v) | Said::Imported(v) => {
                let mut v = v.clone();
                if let Some(o) = v.as_object_mut() {
                    o.remove("schema");
                }
                v
            }
            Said::ThrownAway(d) | Said::Disabled(d) => json!({"digest": d}),
        }
    }

    pub fn to_human(&self, p: Painter) -> String {
        match self {
            Said::List(v) => list(v, p),
            Said::Show(v) => show(v, p),
            Said::Imported(v) => {
                let (id, version, digest) = (one_line(word_of(v, "id")), one_line(word_of(v, "version")), one_line(word_of(v, "digest")));
                tr!("Imported: {id} {version}, {state}.\nWhat KOVAL found in its files: {result}\nLook at it: koval admin plugin show {digest}\n", id, version, state = state(word_of(v, "state")), result = result(word_of(v, "result")), digest)
            }
            Said::ThrownAway(d) => tr!("Thrown away: {digest}\n", digest = d),
            Said::Disabled(d) => tr!("Switched off: {digest}. Builds that run now end with it.\n", digest = d),
        }
    }
}

fn list(v: &Value, p: Painter) -> String {
    let mut out = String::new();
    let plugins = items(v, "plugins");
    if plugins.is_empty() {
        out.push_str(word!("There are no plugins on the server."));
        out.push('\n');
    } else {
        let rows = plugins.iter().map(|r| vec![word_of(r, "id").into(), word_of(r, "version").into(), state(word_of(r, "state")).into(), word_of(r, "kind").into(), word_of(r, "publisher").into(), word_of(r, "digest").into()]).collect();
        out += &table(&["ID", word!("VERSION"), word!("STATE"), word!("KIND"), word!("PUBLISHER"), word!("DIGEST")], rows, &[0, 0, 0, 0, 30, 0], p, |_, c| c.to_string());
    }
    match v["publishers"].as_array() {
        None => out += &tr!("The stored publishers cannot be read; the server's own messages say why.\n"),
        Some(all) if all.is_empty() => out += &tr!("The server knows no publisher, so it takes no plugin.\n"),
        Some(all) => {
            for one in all {
                out += &tr!("Publisher: {id}, who calls themselves {name}\n", id = one_line(word_of(one, "id")), name = say::quoted(word_of(one, "name")));
            }
        }
    }
    let policy = &v["policy"];
    if policy.is_null() {
        out += &tr!("The stored policy cannot be read; the server's own messages say why.\n");
    } else {
        out += &tr!("Policy: languages: {languages}; required scanners: {scanners}; every executable file scanned: {every}\n", languages = list_of(&policy["languages"]), scanners = list_of(&policy["scanners"]), every = if policy["every_file_scanned"] == true { word!("yes") } else { word!("no") });
    }
    out
}

fn show(v: &Value, p: Painter) -> String {
    let (row, m, found) = (&v["plugin"], &v["manifest"], &v["findings"]);
    let mut out = String::new();
    let mut say_line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    say_line(p.bold(&format!("{} {}", one_line(word_of(row, "id")), one_line(word_of(row, "version")))) + ": " + state(word_of(row, "state")));
    say_line(tr!("Digest: {digest}", digest = one_line(word_of(row, "digest"))));
    if let Some(reason) = row["reason"].as_str() {
        say_line(tr!("Reason: {reason}", reason = say::quoted(reason)));
    }
    if m.is_object() {
        say_line(tr!("It says of itself: {name}. {summary}", name = say::quoted(word_of(m, "name")), summary = say::quoted(word_of(m, "summary"))));
        for x in items(m, "permissions") {
            say_line(tr!("Asks for: {permission}, because: {why}", permission = one_line(word_of(x, "name")), why = say::quoted(word_of(x, "why"))));
        }
        say_line(tr!("Files, with the size in bytes and the SHA-384:"));
        for f in items(m, "files") {
            say_line(format!("  {} ({}) {} {}", one_line(word_of(f, "path")), one_line(word_of(f, "role")), f["bytes"].as_u64().unwrap_or(0), one_line(word_of(f, "sha384"))));
        }
    } else {
        say_line(tr!("Its record breaks a rule of this version of KOVAL, so it cannot be shown."));
    }
    let d = &v["difference"];
    if d.is_object() {
        say_line(tr!("Compared with the version in use, {version}:", version = one_line(word_of(d, "version"))));
        for (field, name) in [
            ("permissions_new", word!("new permissions")),
            ("actions_new", word!("new actions")),
            ("actions_wider", word!("now for things of all people")),
            ("routes_run_new", word!("addresses that now run the plugin")),
            ("routes_new", word!("new or changed addresses")),
            ("permissions_gone", word!("permissions no longer asked for")),
            ("actions_gone", word!("actions that are gone")),
            ("files_new", word!("new files")),
            ("files_changed", word!("changed files")),
            ("files_gone", word!("files that are gone")),
            ("other", word!("other parts that differ")),
        ] {
            if !items(d, field).is_empty() {
                say_line(format!("  {name}: {}", list_of(&d[field])));
            }
        }
    }
    say_line(tr!("What KOVAL found in its files: {result}", result = p.bold(result(word_of(found, "result")))));
    let list = |field: &str| -> Vec<Item> { items(found, field).iter().filter_map(|i| serde_json::from_value(i.clone()).ok()).collect() };
    let (own, all) = (list("own"), list("list"));
    for f in own.iter().filter_map(Item::finding) {
        say_line(format!("  {} {}", word!("KOVAL SAW ITSELF:"), say::sentence(&f).show(lang::current())));
    }
    for i in all.iter().filter(|i| !COUNTED.contains(&i.code.as_str())) {
        if let Some(f) = i.finding() {
            let head = if is_error(&i.code) { word!("ERROR") } else { word!("WARNING") };
            say_line(format!("  {head} {}", say::sentence(&f).show(lang::current())));
        }
    }
    for (code, n) in found["totals"].as_object().into_iter().flatten() {
        let (n, listed) = (n.as_u64().unwrap_or(0), own.iter().chain(&all).filter(|i| i.code == *code).count() as u64);
        if COUNTED.contains(&code.as_str()) {
            let n = if code == "address" { found["hosts"].as_u64().unwrap_or(n) } else { n };
            say_line(format!("  {}: {n}", say::counted(code).show(lang::current())));
        } else if n > listed {
            say_line(tr!("  ... and {count} more of the kind {kind}", count = n - listed, kind = one_line(code)));
        }
    }
    say_line(tr!("Builds it took part in (at most 200): {count}", count = items(v, "jobs").len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_leads_to_no_other_address() {
        assert!(digest(&format!("sha384:{}", "a".repeat(96))).is_ok());
        for bad in ["", "sha384:", "sha384:../..", &format!("sha384:{}", "A".repeat(96)), &format!("sha384:{}/", "a".repeat(95)), &"a".repeat(96)] {
            assert!(digest(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn grants_are_collected_by_action() {
        let g = |v: &[&str]| grants(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(g(&["a.b=koval-read", "a.b=koval-build", "a.b=koval-read"]).unwrap(), json!({"a.b": ["koval-read", "koval-build"]}));
        assert_eq!(g(&[]).unwrap(), json!({}));
        assert!(g(&["a.b"]).is_err() && g(&["=x"]).is_err() && g(&["a="]).is_err());
    }
}
