//! What the four commands print. Words from outside are cleaned, quoted and
//! never begin a line: every further line of a long one starts with a mark.

use koval_client::lang::{self, Text};
use koval_client::{tr, word};
use koval_plugin_format::manifest::{Manifest, PluginKind};
use koval_plugin_format::text::clean_line;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const WIDTH: usize = 78;
const MARK: &str = "    | ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    /// Stable, for `--json`.
    pub code: &'static str,
    pub file: String,
    /// The path as it is, not shortened: what makes two findings one.
    pub raw: String,
    pub line: Option<u32>,
    pub value: String,
    /// Against the older version, when one was given.
    pub new: Option<bool>,
    /// Whether the image's own package list names the file.
    pub package: Option<bool>,
    /// The sentence of a refusal, in the reader's language.
    pub text: Option<Text>,
}

impl Finding {
    pub fn new(level: Level, code: &'static str, file: &str, value: &str) -> Finding {
        Finding { level, code, file: clean_line(file, 8192), raw: file.to_string(), line: None, value: clean_line(value, 300), new: None, package: None, text: None }
    }
}

/// The kinds that are shown one by one, errors first; all others are counted.
const SINGLE: &[&str] = &[
    "refused", "private_key", "entry_missing", "no_pass_hook", "wrong_llvm", "other_plugin", "publisher_changed", "not_read", "not_judged", "new_permission",
    "new_destination", "older_version", "new_keys", "entry_network", "preload", "script_address", "raw_syscall", "packed", "fetch_script", "eval_decoded",
    "unknown_llvm", "no_package_list", "new_action", "new_route", "changed_field", "removed_file", "c_library",
];
const COUNTED: &[&str] = &["network_imports", "dlopen", "ptrace", "mount", "unknown_syscall", "other_machine", "key_in_program", "setid", "fetcher", "unpackaged", "address", "omitted", "changed_file"];
/// Kinds that say a part was not looked at or cannot be judged.
const NOT_JUDGED: &[&str] = &["not_read", "not_judged"];
/// Lines of permissions or servers that are named; the rest are counted.
const NAMED: usize = 4;

/// The stable code with this name; signing and listing kinds are not sent by
/// the reading child.
pub fn code(name: &str) -> Option<&'static str> {
    SINGLE.iter().chain(COUNTED).find(|c| **c == name).copied()
}

#[derive(Debug, Clone)]
pub struct Report {
    plugin: Option<(String, String, &'static str, String)>,
    asks: Vec<String>,
    sends_to: Vec<String>,
    digest: Option<String>,
    signature: &'static str,
    pub against: Option<(String, String, &'static str)>,
    pub findings: Vec<Finding>,
    pub totals: BTreeMap<&'static str, usize>,
    /// Servers whose addresses were found.
    pub hosts: usize,
    all: bool,
}

impl Report {
    /// The head of a report; what was found is put in afterwards.
    pub fn new(manifest: Option<&Manifest>, digest: Option<String>, signature: &'static str, all: bool) -> Report {
        let kind = |k| match k {
            PluginKind::Language => "language",
            PluginKind::CompilerPass => "compiler-pass",
            PluginKind::Scanner => "scanner",
            PluginKind::Notifier => "notifier",
        };
        Report {
            plugin: manifest.map(|m| (m.id.clone(), m.version.clone(), kind(m.kind), m.publisher.clone())),
            asks: manifest.iter().flat_map(|m| m.permissions.iter().map(|p| clean_line(&p.name, 100))).collect(),
            sends_to: manifest
                .iter()
                .flat_map(|m| m.sends_to.iter().map(|d| d.host.clone().unwrap_or_else(|| format!("setting:{}", d.host_from_setting.as_deref().unwrap_or("")))))
                .collect(),
            digest,
            signature,
            against: None,
            findings: Vec::new(),
            totals: BTreeMap::new(),
            hosts: 0,
            all,
        }
    }

    pub fn result(&self) -> &'static str {
        if self.findings.iter().any(|f| f.level == Level::Error) {
            "error"
        } else if self.findings.iter().any(|f| NOT_JUDGED.contains(&f.code)) {
            "incomplete"
        } else if !self.findings.is_empty() {
            "warning"
        } else {
            "nothing_found"
        }
    }

    fn json(&self) -> Value {
        let findings: Vec<Value> = self
            .findings
            .iter()
            .map(|f| {
                json!({"level": if f.level == Level::Error { "error" } else { "warning" }, "code": f.code, "file": f.file, "line": f.line,
                    "value": f.value, "new": f.new, "in_package_list": f.package})
            })
            .collect();
        // Per kind, how many are not in `findings`: only the first are kept.
        let truncated: BTreeMap<&str, usize> = self
            .totals
            .iter()
            .filter_map(|(code, total)| {
                let listed = self.findings.iter().filter(|f| f.code == *code).count();
                (*total > listed).then(|| (*code, total - listed))
            })
            .collect();
        json!({
            "result": self.result(),
            "plugin": self.plugin.as_ref().map(|(id, version, kind, publisher)| json!({"id": id, "version": version, "kind": kind, "publisher": publisher,
                "digest": self.digest, "permissions": self.asks, "sends_to": self.sends_to})),
            "signature": self.signature,
            "against": self.against.as_ref().map(|(version, digest, signature)| json!({"version": version, "digest": digest, "signature": signature})),
            "truncated": truncated,
            "totals": self.totals,
            "findings": findings,
        })
    }

    fn human(&self) -> String {
        let mut out = String::new();
        match &self.plugin {
            Some((id, version, kind, publisher)) => {
                line(&mut out, "", &tr!("Plugin {id} {version}, {kind}, publisher {publisher} (its own words)", id = quoted(id), version = quoted(version), kind, publisher = quoted(publisher)));
            }
            None => line(&mut out, "", word!("The file cannot be read as a plugin package.")),
        }
        // Who, what and the verdict first: nothing of the package can push
        // them off the screen.
        line(
            &mut out,
            "",
            match self.signature {
                "verified" => word!("Signatures: both verified with the publisher file given."),
                "not_checked" => word!("Signatures: NOT CHECKED, anybody may have made this file (give --publisher FILE)."),
                "unsigned" => word!("Signatures: none, this file is not signed."),
                _ => word!("Signatures: REFUSED."),
            },
        );
        if let Some(digest) = &self.digest {
            line(&mut out, "", &tr!("Digest: {digest}", digest));
        }
        line(
            &mut out,
            "",
            match self.result() {
                "error" => word!("Result: ERROR."),
                "incomplete" => word!("Result: NOT ALL COULD BE JUDGED."),
                "warning" => word!("Result: warnings."),
                _ => word!("Result: nothing found."),
            },
        );
        if self.plugin.is_some() {
            let list = |v: &[String]| {
                if v.is_empty() {
                    return word!("nothing").to_string();
                }
                let shown = if self.all { v.len() } else { NAMED };
                let mut said = v.iter().take(shown).map(|s| quoted(s)).collect::<Vec<_>>().join(", ");
                if v.len() > shown {
                    said.push(' ');
                    said += &tr!("and {count} more", count = v.len() - shown);
                }
                said
            };
            line(&mut out, "", &tr!("Asks for: {permissions}. Sends to: {servers}.", permissions = list(&self.asks), servers = list(&self.sends_to)));
        }
        if let Some((version, _, signature)) = &self.against {
            let mut said = tr!("Compared with version {version}.", version = quoted(version));
            if *signature != "verified" {
                said.push(' ');
                said += word!("The signatures of that older file are NOT verified.");
            }
            line(&mut out, "", &said);
        }
        // Errors, then what is new, then the rest. The signature line has said
        // what `unsigned` and `signer_not_checked` say.
        let errors: Vec<&Finding> = self.findings.iter().filter(|f| f.level == Level::Error).collect();
        self.section(&mut out, word!("ERROR"), &errors, SINGLE, 5);
        let warnings: Vec<&Finding> = self.findings.iter().filter(|f| f.level == Level::Warning).collect();
        let new: Vec<&Finding> = warnings.iter().filter(|f| f.new == Some(true)).copied().collect();
        self.section(&mut out, word!("NEW"), &new, SINGLE, 3);
        self.section(&mut out, word!("NEW"), &new, &COUNTED[..COUNTED.len() - 1], 2);
        let rest: Vec<&Finding> = warnings.iter().filter(|f| f.new != Some(true)).copied().collect();
        self.section(&mut out, word!("WARNING"), &rest, SINGLE, 3);
        self.counts(&mut out);
        line(&mut out, "", word!("This is not a proof of safety: choices made while running are not seen."));
        out
    }

    /// The findings of these kinds, one a line, and of each kind at most
    /// `quota`, so that no kind pushes another off the screen.
    fn section(&self, out: &mut String, head: &str, findings: &[&Finding], kinds: &[&str], quota: usize) {
        for kind in kinds {
            let mut of: Vec<&Finding> = findings.iter().filter(|f| f.code == *kind).copied().collect();
            if of.is_empty() {
                continue;
            }
            if *kind == "c_library" && !self.all {
                // One line for all the C libraries.
                let mut names = of.iter().take(3).map(|f| quoted_path(&f.file)).collect::<Vec<_>>().join(", ");
                if of.len() > 3 {
                    names.push(' ');
                    names += &tr!("and {count} more", count = of.len() - 3);
                }
                line(out, head, &tr!("system calls of C libraries ({count} files), not examined: {names}", count = of.len(), names));
                continue;
            }
            // One line for one address, and for one program that calls past the
            // C library, whatever the number of places.
            let group = |f: &Finding| if *kind == "raw_syscall" { f.file.clone() } else { f.value.clone() };
            let mut places: BTreeMap<String, usize> = BTreeMap::new();
            if matches!(*kind, "script_address" | "raw_syscall") && !self.all {
                of.retain(|f| {
                    let n = places.entry(group(f)).or_default();
                    *n += 1;
                    *n == 1
                });
            }
            let quota = if self.all { usize::MAX } else { quota };
            for f in of.iter().take(quota) {
                let mut said = sentence(f);
                let more = places.get(&group(f)).map_or(0, |n| n - 1);
                if more > 0 {
                    said.push(' ');
                    said += &tr!("(and {count} more places)", count = more);
                }
                line(out, head, &said);
            }
            let more = of.len().saturating_sub(quota);
            if more > 0 {
                line(out, head, &tr!("... and {count} more of the kind {kind} (--all lists them)", count = more, kind));
            }
            // Those that were counted and not kept.
            let kept = self.findings.iter().filter(|f| f.code == *kind).count();
            let dropped = self.totals.get(kind).map_or(0, |total| total.saturating_sub(kept));
            if dropped > 0 {
                line(out, head, &tr!("{count} more of the kind {kind} were not kept: too many", count = dropped, kind));
            }
        }
    }

    /// The counted kinds as one paragraph: an honest image has thousands.
    fn counts(&self, out: &mut String) {
        let mut parts = Vec::new();
        for kind in COUNTED {
            let of: Vec<&Finding> = self.findings.iter().filter(|f| f.code == *kind).collect();
            if of.is_empty() {
                continue;
            }
            let count = if *kind == "address" { self.hosts } else { self.totals.get(kind).copied().unwrap_or(0).max(of.len()) };
            let name = match *kind {
                "network_imports" => word!("import network functions"),
                "dlopen" => word!("load code (dlopen)"),
                "ptrace" => word!("trace programs (ptrace)"),
                "mount" => word!("mount file systems"),
                "unknown_syscall" => word!("unreadable system calls"),
                "other_machine" => word!("for another processor, not examined"),
                "key_in_program" => word!("private key text inside a program"),
                "setid" => word!("set-user-id or set-group-id"),
                "fetcher" => word!("fetch from the network"),
                "unpackaged" => word!("in no distribution package"),
                "omitted" => word!("files with more findings than listed"),
                "changed_file" => word!("new or changed files"),
                _ => word!("servers not in sends_to"),
            };
            let listed = of.iter().filter(|f| f.package == Some(true)).count();
            let listed = if listed > 0 && *kind != "address" { format!(" ({listed})") } else { String::new() };
            parts.push(format!("{name}: {count}{listed}"));
        }
        if parts.is_empty() {
            return;
        }
        line(out, "", &tr!("Counted, not judged; in brackets those of distribution packages, says the image (--all lists them): {counts}", counts = parts.join(", ")));
        if self.all {
            for f in self.findings.iter().filter(|f| COUNTED.contains(&f.code)) {
                line(out, "  ", &sentence(f));
            }
        }
    }
}

/// A value from outside, short, in quotes it cannot close.
fn quoted(s: &str) -> String {
    let s = s.replace('"', "'");
    let count = s.chars().count();
    let short = if count > 60 {
        // The end of a path says more than its start.
        let tail: String = s.chars().skip(count - 28).collect();
        format!("{}...{}", clean_line(&s, 28), clean_line(&tail, 28))
    } else {
        clean_line(&s, 60)
    };
    format!("\"{short}\"")
}

/// A path of an image: what is not ASCII is shown by its number, so that no
/// name looks like another.
fn quoted_path(s: &str) -> String {
    let plain: String = s.chars().map(|c| if c.is_ascii() { c.to_string() } else { c.escape_unicode().to_string() }).collect();
    quoted(&plain)
}

/// Columns of a character, rather too many than too few.
fn columns(c: char) -> usize {
    if u32::from(c) < 0x300 {
        1
    } else {
        2
    }
}

/// `head` and `body` in lines of at most [`WIDTH`] columns; only the first
/// begins at the margin of `head`.
fn line(out: &mut String, head: &str, body: &str) {
    let mut current = match head {
        "" => String::new(),
        h if h.trim().is_empty() => h.to_string(),
        h => format!("{h:<9}"),
    };
    let mut width: usize = current.chars().map(columns).sum();
    let mut fresh = true;
    for word in body.split(' ') {
        let mut rest = word;
        loop {
            let length: usize = rest.chars().map(columns).sum();
            let space = usize::from(!fresh);
            if width + space + length <= WIDTH {
                if !fresh {
                    current.push(' ');
                }
                current.push_str(rest);
                width += space + length;
                fresh = false;
                break;
            }
            if fresh || (length > WIDTH - MARK.len() && width + 2 < WIDTH) {
                // A word longer than a line is cut, and begins where it can.
                if !fresh {
                    current.push(' ');
                    width += 1;
                }
                let mut used = width;
                let cut = rest.char_indices().find(|(_, c)| {
                    used += columns(*c);
                    used > WIDTH
                });
                let at = cut.map_or(rest.len(), |(i, _)| i);
                current.push_str(&rest[..at]);
                rest = &rest[at..];
            }
            out.push_str(&current);
            out.push('\n');
            current = MARK.to_string();
            width = MARK.len();
            fresh = true;
        }
    }
    out.push_str(&current);
    out.push('\n');
}

fn sentence(f: &Finding) -> String {
    let file = match f.line {
        Some(n) => format!("{}:{n}", quoted_path(&f.file)),
        None => quoted_path(&f.file),
    };
    let value = quoted(&f.value);
    let said = match f.code {
        "refused" => tr!("KOVAL does not take this package: {why}", why = f.text.as_ref().map_or_else(|| f.value.clone(), |t| t.show(lang::current()))),
        "private_key" => tr!("a private key is inside: {file}", file),
        "entry_missing" => tr!("the program that KOVAL would start is not in the image: {file}", file),
        "no_pass_hook" => tr!("no file on the drive is an LLVM pass plugin, though the plugin promises one for LLVM {value}", value),
        "wrong_llvm" => tr!("the pass plugin {file} is for another LLVM than promised (promised / found: {value})", file, value),
        "unknown_llvm" => tr!("it cannot be told for which LLVM the pass plugin {file} was built (promised: {value})", file, value),
        "other_plugin" => tr!("this is another plugin than the one compared with, {value}", value),
        "publisher_changed" => tr!("ANOTHER PUBLISHER than before, which was {value}: an id belongs to its first publisher", value),
        "new_keys" => tr!("signed with other keys than the older version"),
        "older_version" => tr!("NOT NEWER than the version compared with, {value}", value),
        "unsigned" => tr!("not signed"),
        "signer_not_checked" => tr!("the signer was not checked"),
        "not_read" => match f.value.as_str() {
            "older" => tr!("the older version was not fully looked at, so \"new\" may be wrong"),
            "not_squashfs" => tr!("NOT LOOKED AT, it is not a squashfs image: {file}", file),
            "no_tools" => tr!("NOT LOOKED AT, bwrap and unsquashfs are needed (packages bubblewrap, squashfs-tools): {file}", file),
            "no_sandbox" => tr!("NOT LOOKED AT, the sandbox (bwrap) cannot start here: {file}", file),
            "too_large" => tr!("NOT LOOKED AT, it is too large to unpack here: {file}", file),
            "partly" => tr!("only PARTLY LOOKED AT, some of it could not be unpacked or read: {file}", file),
            _ => tr!("NOT LOOKED AT, it could not be unpacked: {file}", file),
        },
        "not_judged" => match f.value.as_str() {
            "too_large" => tr!("NOT JUDGED, too large to read here: {file}", file),
            "total" => tr!("NOT JUDGED, the package holds more than is read; from here: {file}", file),
            "limit" => tr!("NOT JUDGED, the reading stopped at a limit of memory or time: much was not looked at"),
            "format" => tr!("NOT JUDGED, a program of a form that cannot be read: {file}", file),
            "symbols" => tr!("NOT JUDGED, the program's symbol tables disagree or are cut: {file}", file),
            "overlap" => tr!("NOT JUDGED, the program's executable parts overlap or are cut: {file}", file),
            "trailing" => tr!("NOT JUDGED, there are bytes after the end of the file system: {file}", file),
            "attributes" => tr!("NOT JUDGED, extended file attributes (such as capabilities) are not read: {file}", file),
            _ => tr!("NOT JUDGED, it could not be read: {file}", file),
        },
        "entry_network" => tr!("the program that KOVAL starts uses the network: {file}", file),
        "preload" => tr!("every program is made to load a library named in {file}", file),
        "no_package_list" => tr!("the image has no list of its packages"),
        "script_address" => tr!("a script that uses the network names {value}, not in sends_to: {file}", value, file),
        "fetch_script" => tr!("a script starts {value}: {file}", value, file),
        "eval_decoded" => tr!("a script runs text that it decodes: {file}", file),
        "raw_syscall" => tr!("network system call past the C library, number {value}: {file}", value = clean_line(&f.value, 60), file),
        "packed" => tr!("packed, or without section table, so it cannot be read: {file}", file),
        "c_library" => tr!("network system calls in a file that exports what a C library exports: {file}", file),
        "new_permission" => tr!("asks for a new permission: {value}", value),
        "new_destination" => tr!("sends to a new or wider place: {value}", value),
        "new_action" => tr!("a new or wider action: {value}", value),
        "new_route" => tr!("a new or changed route: {value}", value),
        "changed_field" => tr!("the manifest changed in: {value}", value),
        "removed_file" => tr!("a file of the older version is gone: {value}", value),
        "omitted" => tr!("more than are listed ({value}) in {file}", value, file),
        "network_imports" => tr!("imports network functions: {file}", file),
        "dlopen" => tr!("loads code while running: {file}", file),
        "ptrace" => tr!("can trace other programs: {file}", file),
        "mount" => tr!("can mount file systems: {file}", file),
        "unknown_syscall" => tr!("system calls with a number that cannot be read: {file}", file),
        "other_machine" => tr!("code for another processor: {file}", file),
        "setid" => tr!("set-user-id or set-group-id: {file}", file),
        "fetcher" => tr!("fetches from the network: {file}", file),
        "unpackaged" => tr!("in no distribution package: {file}", file),
        "address" => tr!("address {value} in {file}", value, file),
        "key_in_program" => tr!("private key text inside a program: {file}", file),
        "changed_file" => tr!("new or changed: {file}", file),
        _ => format!("{} {file} {value}", f.code),
    };
    if f.new == Some(false) {
        said + " " + word!("(was there before)")
    } else {
        said
    }
}

/// The exit code of `check` when a part was not looked at or cannot be judged.
const NOT_ALL_JUDGED: i32 = 21;

/// What a command of `koval plugin` has done.
#[derive(Debug, Clone)]
pub enum Done {
    Key { publisher: String, publisher_file: String, keys: Vec<(&'static str, String)> },
    Packed { file: String, bytes: u64, id: String, version: String, digest: String },
    Signed { file: String, bytes: u64, id: String, version: String, digest: String, publisher: String },
    Check(Box<Report>),
}

impl Done {
    pub fn kind(&self) -> &'static str {
        match self {
            Done::Key { .. } => "plugin_keys",
            Done::Packed { .. } => "plugin_packed",
            Done::Signed { .. } => "plugin_signed",
            Done::Check(_) => "plugin_check",
        }
    }

    /// 0, or for `check` 5 with warnings and 20 with errors.
    pub fn exit_code(&self) -> i32 {
        use koval_client::error::ExitCode;
        match self {
            Done::Check(r) => match r.result() {
                "error" => ExitCode::VerifyFailed.code(),
                "incomplete" => NOT_ALL_JUDGED,
                "warning" => ExitCode::Policy.code(),
                _ => 0,
            },
            _ => 0,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Done::Key { publisher, publisher_file, keys } => {
                json!({"publisher": publisher, "publisher_file": publisher_file, "keys": keys.iter().map(|(alg, keyid)| json!({"alg": alg, "keyid": keyid})).collect::<Vec<_>>()})
            }
            Done::Packed { file, bytes, id, version, digest } => json!({"file": file, "bytes": bytes, "id": id, "version": version, "digest": digest}),
            Done::Signed { file, bytes, id, version, digest, publisher } => {
                json!({"file": file, "bytes": bytes, "id": id, "version": version, "digest": digest, "publisher": publisher})
            }
            Done::Check(r) => r.json(),
        }
    }

    pub fn to_human(&self) -> String {
        let plain = |s: &str| clean_line(s, 300);
        match self {
            Done::Key { publisher, publisher_file, keys } => {
                let ids: String = keys.iter().map(|(alg, keyid)| format!("  {alg}\n    {keyid}\n")).collect();
                tr!(
                    "Keys of the publisher {publisher} made. Publisher file: {file}\nKey ids, to compare over a second way:\n{ids}Keep the secret key files of that folder to yourself and out of the sources.\n",
                    publisher = plain(publisher),
                    file = plain(publisher_file),
                    ids
                )
            }
            Done::Packed { file, bytes, digest, .. } => tr!("Packed, not signed yet: {file} ({bytes} bytes)\nDigest: {digest}\n", file = plain(file), bytes, digest),
            Done::Signed { file, bytes, digest, publisher, .. } => {
                tr!("Signed by {publisher}: {file} ({bytes} bytes)\nDigest: {digest}\n", publisher = plain(publisher), file = plain(file), bytes, digest)
            }
            Done::Check(r) => r.human(),
        }
    }
}
