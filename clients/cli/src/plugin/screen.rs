//! What the four commands print. Words from outside are cleaned, quoted and
//! never begin a line: every further line of a long one starts with a mark.

use koval_client::lang;
use koval_client::{tr, word};
use koval_plugin_check::say::{self, quoted, quoted_path};
use koval_plugin_check::{Checked, Finding, Level, Older, COUNTED, SINGLE};
use koval_plugin_format::manifest::PluginKind;
use koval_plugin_format::text::clean_line;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const WIDTH: usize = 78;
const MARK: &str = "    | ";

/// Lines of permissions or servers that are named; the rest are counted.
const NAMED: usize = 4;
/// C libraries that are named: what is not examined is not hidden behind others.
const LIBRARIES: usize = 10;

#[derive(Debug, Clone)]
pub struct Report {
    plugin: Option<(String, String, &'static str, String)>,
    asks: Vec<String>,
    sends_to: Vec<String>,
    digest: Option<String>,
    signature: &'static str,
    against: Option<Older>,
    findings: Vec<Finding>,
    totals: BTreeMap<&'static str, usize>,
    /// Servers whose addresses were found.
    hosts: usize,
    all: bool,
}

impl Report {
    /// `all`: every finding is shown, not only the first screen.
    pub fn new(found: Checked, all: bool) -> Report {
        let Checked { manifest, digest, signature, against, findings, totals, hosts } = found;
        let manifest = manifest.as_ref();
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
            against,
            findings,
            totals,
            hosts,
            all,
        }
    }

    pub fn result(&self) -> &'static str {
        koval_plugin_check::result(&self.findings)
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
            "against": self.against.as_ref().map(|o| json!({"version": o.version, "digest": o.digest, "signature": o.signature})),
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
        if let Some(Older { version, signature, .. }) = &self.against {
            let mut said = tr!("Compared with version {version}.", version = quoted(version));
            if *signature != "verified" {
                said.push(' ');
                said += word!("The signatures of that older file are NOT verified.");
            }
            line(&mut out, "", &said);
        }
        // First what was seen here and not told by the process that read the
        // package: one line for one reason.
        let own: Vec<&Finding> = self.findings.iter().filter(|f| f.own).collect();
        let mut said: Vec<(&str, &str)> = Vec::new();
        for f in &own {
            if self.all || !said.contains(&(f.code, f.group())) {
                said.push((f.code, f.group()));
                let same = own.iter().filter(|o| (o.code, o.group()) == (f.code, f.group())).count();
                let mut what = sentence(f);
                if same > 1 && !self.all {
                    what.push(' ');
                    what += &tr!("(and {count} more places)", count = same - 1);
                }
                line(&mut out, if f.new == Some(true) { word!("NEW") } else { word!("WARNING") }, &what);
            }
        }
        // Errors, then what is new, then the rest. The signature line has said
        // what `unsigned` and `signer_not_checked` say.
        let errors: Vec<&Finding> = self.findings.iter().filter(|f| f.level == Level::Error).collect();
        self.section(&mut out, word!("ERROR"), &errors, SINGLE, 5);
        let warnings: Vec<&Finding> = self.findings.iter().filter(|f| f.level == Level::Warning && !f.own).collect();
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
                let name = |f: &&Finding| match f.package {
                    Some(false) => format!("{} ({})", quoted_path(&f.file), word!("in no distribution package")),
                    _ => quoted_path(&f.file),
                };
                let mut names = of.iter().take(LIBRARIES).map(name).collect::<Vec<_>>().join(", ");
                if of.len() > LIBRARIES {
                    names.push(' ');
                    names += &tr!("and {count} more", count = of.len() - LIBRARIES);
                }
                line(out, head, &tr!("system calls of C libraries ({count} files), not examined: {names}", count = of.len(), names));
                continue;
            }
            // One line for one address, and for one program that calls past the
            // C library, whatever the number of places.
            let group = |f: &Finding| f.group().to_string();
            let mut places: BTreeMap<String, usize> = BTreeMap::new();
            if matches!(*kind, "script_address" | "raw_syscall") && !self.all {
                of.retain(|f| {
                    let n = places.entry(group(f)).or_default();
                    *n += 1;
                    *n == 1
                });
            }
            // Before any repetition, one of each group.
            let mut seen = std::collections::HashSet::new();
            let (first, again): (Vec<&Finding>, Vec<&Finding>) = of.into_iter().partition(|f| seen.insert(f.group()));
            let of: Vec<&Finding> = first.into_iter().chain(again).collect();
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
            let name = say::counted(kind).show(lang::current());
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
    let said = say::sentence(f).show(lang::current());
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
