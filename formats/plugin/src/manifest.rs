//! The manifest and the rules of each kind of plugin (the sheet).
//!
//! [`Manifest::parse`] takes only canonical JSON, without `null`, without an
//! unknown field and without forbidden characters, in the exact form that the
//! types below write. Then the rules run; the first broken one is reported.

use crate::function::Function;
use crate::{text, Error, Kind, Result, Text};
use koval_lang::text;
use koval_provenance::digest::sha384;
use koval_provenance::jcs;
use koval_provenance::keys::Algorithm;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const FORMAT: u16 = 1;
pub const PROTOCOL: u64 = 0;
pub const MAX_MANIFEST: usize = 1 << 20;
pub const MAX_FILES: usize = 1024;
/// The most drives of a compiler pass: one for each LLVM.
pub const MAX_DRIVES: usize = 16;
/// The largest zip, and so more than the largest file.
pub const MAX_ZIP: u64 = 2 << 30;
/// The largest documentation or translation file; they are read into memory.
pub const MAX_TEXT_FILE: u64 = 1 << 20;

/// Every action of the core, the 33 of its table. The first word of each is no
/// plugin's id, so no plugin can declare an action of the core. The core
/// compares its table with this list exactly.
pub const CORE_ACTIONS: &[&str] = &[
    "account.block", "account.read", "admin.lock", "artifact.read", "audit.read", "cache.purge", "data.purge", "factor.enrol", "factor.read",
    "factor.remove", "invite.write", "job.cancel", "guard.allow", "job.create", "job.plan", "job.read", "key.revoke", "notice.lower", "notice.write", "pair.create",
    "pair.revoke", "pgo.read", "pgo.write", "plugin.authorize", "plugin.import", "plugin.read", "plugin.remove", "plugin.stop", "policy.write",
    "rights.grant", "self.read", "webhook.create", "webhook.delete", "webhook.read",
];

/// Further ids that no plugin may have: built-in commands of `koval` (today's
/// and planned ones) and parts of KOVAL.
pub const RESERVED_IDS: &[&str] = &[
    "access", "act", "admin", "api", "approve", "auth", "build", "completions", "computer", "config", "core", "events", "explain", "guard", "help",
    "install-code", "keycloak", "keys", "koval", "koval-cli", "koval-panel", "lock", "log", "login", "logout", "people", "phone", "plan", "plugins", "probe",
    "schema", "server", "token", "tokens", "unlock", "user", "users", "verify", "version", "whoami",
];

/// Whether `id` is kept from plugins.
pub fn is_reserved(id: &str) -> bool {
    RESERVED_IDS.contains(&id) || CORE_ACTIONS.iter().any(|a| a.split_once('.').is_some_and(|(first, _)| first == id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    Language,
    CompilerPass,
    Scanner,
    Notifier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestData {
    pub format: u64,
    pub protocol: u64,
    pub id: String,
    pub version: String,
    pub kind: PluginKind,
    pub name: String,
    pub summary: String,
    pub license: String,
    pub publisher: String,
    pub created: String,
    pub signers: Vec<SignerEntry>,
    pub files: Vec<FileEntry>,
    pub permissions: Vec<Permission>,
    pub sends_to: Vec<Destination>,
    pub api: Api,
    pub function: Function,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renderers: Option<Vec<Renderer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware_profile_versions: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resources: Option<Resources>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provides: Option<Vec<Hook>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scanner: Option<Scanner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<BTreeMap<String, Setting>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerEntry {
    pub alg: String,
    pub keyid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Data,
    Docs,
    Texts,
    Rootfs,
    Drive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    pub role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    pub bytes: u64,
    pub sha384: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permission {
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_from_setting: Option<String>,
    pub port: u16,
    pub methods: Vec<String>,
    pub path_prefix: String,
    /// Names of query parameters that a request may have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<Vec<String>>,
    /// What is sent, in plain words.
    pub data: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_header: Option<SecretHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretHeader {
    pub name: String,
    pub setting: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingType {
    Secret,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    #[serde(rename = "type")]
    pub kind: SettingType,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Api {
    pub actions: Vec<Action>,
    pub routes: Vec<Route>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Own,
    All,
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub scope: Scope,
    /// Bundles the plugin proposes; the administrator decides.
    pub suggest: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    File,
    Result,
    /// Checked, and answered with "not in this version" by 0.1.0.
    Run,
}

impl Answer {
    /// As the manifest writes it.
    pub fn word(self) -> &'static str {
        match self {
            Answer::File => "file",
            Answer::Result => "result",
            Answer::Run => "run",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: String,
    pub method: String,
    pub path: String,
    pub answer: Answer,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// JSON pointer into the recorded result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<String>,
    pub needs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_access: Option<JobAccess>,
    /// May only lower the limits of the core.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<Limits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobAccess {
    pub param: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_kib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_kib: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Renderer {
    pub id: String,
    pub min_version: String,
    pub required: bool,
    pub plugin: RendererPlugin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RendererPlugin {
    pub id: String,
    pub version: String,
    /// Shown as text; KOVAL has not checked it and fetches nothing.
    #[serde(rename = "where")]
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    pub min_memory_mib: u64,
    pub default_timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    /// Ordered: the first hit speaks for this language.
    pub detect: Vec<Detect>,
    pub targets: Vec<String>,
    pub flags: String,
    pub fetch: String,
    pub pass_default: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_values: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hooks: Option<Vec<Hook>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<BTreeMap<String, BuildOption>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refuse: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub interface: String,
    pub llvm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildOption {
    #[serde(rename = "type")]
    pub kind: String,
    pub max_items: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scanner {
    pub file_types: Vec<String>,
}

pub(crate) fn bad(what: Text) -> Error {
    Error::new(Kind::Manifest, what)
}

/// A value of the manifest, fit to be shown in a message.
pub(crate) fn shown(s: &str) -> String {
    text::clean_line(s, 80)
}

pub(crate) fn require(ok: bool, what: impl FnOnce() -> Text) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(bad(what()))
    }
}

/// `[a-z]` then `[a-z0-9-]`, at most 64: ids of plugins and publishers.
pub fn is_id(s: &str) -> bool {
    s.len() <= 64 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// [`is_id`] that also allows `_`: names inside one manifest.
pub(crate) fn is_name(s: &str) -> bool {
    s.len() <= 64 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// A text for people: not empty, at most `max` characters.
pub(crate) fn words(s: &str, max: usize) -> Result<()> {
    require(!s.trim().is_empty() && s.chars().count() <= max, || text!("a text is empty or longer than {max} characters: {value}", max, value = shown(s)))
}

fn name(s: &str) -> Result<()> {
    require(is_name(s), || text!("not a plain name: {value}", value = shown(s)))
}

pub(crate) fn unique<'a>(items: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for i in items {
        require(seen.insert(i), || text!("listed twice: {value}", value = shown(i)))?;
    }
    Ok(())
}

fn list<'a>(items: impl ExactSizeIterator<Item = &'a str>, max: usize) -> Result<()> {
    require(items.len() <= max, || text!("a list is longer than {max} entries", max))?;
    unique(items)
}

/// `[a-z0-9]` then `[a-z0-9._-]`, at most 64 a part, at most 8 parts.
pub fn is_path(s: &str) -> bool {
    let part = |p: &str| {
        p.len() <= 64
            && p.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    };
    s.split('/').count() <= 8 && s.split('/').all(part)
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}

/// `1.2` or `1.2.3`.
fn is_version(s: &str, parts: std::ops::RangeInclusive<usize>) -> bool {
    parts.contains(&s.split('.').count()) && s.split('.').all(number)
}

/// RFC 3339 in UTC, to the second, on a day of the calendar:
/// `2026-12-24T00:00:00Z`.
pub(crate) fn is_time(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 20 {
        return false;
    }
    let shape = b"0000-00-00T00:00:00Z".iter().zip(b).all(|(p, c)| if *p == b'0' { c.is_ascii_digit() } else { p == c });
    let n = |at: usize| u32::from(b[at] - b'0') * 10 + u32::from(b[at + 1] - b'0');
    if !shape {
        return false;
    }
    let year = n(0) * 100 + n(2);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match n(5) {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=days).contains(&n(8)) && n(11) < 24 && n(14) < 60 && n(17) < 60
}

/// A DNS name with a top level of letters: no address in any notation, no
/// wildcard, no trailing dot.
fn is_host(s: &str) -> bool {
    let label = |l: &str| {
        (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let labels: Vec<&str> = s.split('.').collect();
    let top = labels.last().is_some_and(|t| t.starts_with("xn--") || (t.len() >= 2 && t.bytes().all(|b| b.is_ascii_lowercase())));
    s.len() <= 253 && labels.len() >= 2 && labels.iter().all(|l| label(l)) && top
}

/// `https://`, a host and a plain path: no user, port, query or fragment, so
/// that the address shows its real server.
fn is_address(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else { return false };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    s.len() <= 300 && is_host(host) && (path.is_empty() || is_path_prefix(path))
}

fn is_path_prefix(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('/') else { return false };
    let segment = |p: &str| p != "." && p != ".." && !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b));
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    s.len() <= 200 && (rest.is_empty() || rest.split('/').all(segment))
}

fn walk(v: &Value) -> Result<()> {
    let line = |s: &str| {
        require(text::is_line(s), || text!("a control, direction or invisible character in: {value}", value = shown(s)))?;
        require(text::is_plain_line(s), || text!("a text with another space than U+0020, two spaces in a row or a pile of marks: {value}", value = shown(s)))
    };
    match v {
        Value::Null => Err(bad(text!("null is not a value of the manifest"))),
        Value::String(s) => line(s),
        Value::Array(a) => a.iter().try_for_each(walk),
        Value::Object(m) => m.iter().try_for_each(|(k, v)| {
            line(k)?;
            walk(v)
        }),
        Value::Bool(_) | Value::Number(_) => Ok(()),
    }
}

/// A manifest that passed every rule. It comes only from
/// [`Manifest::parse`] and [`ManifestData::to_checked`], and reads like its
/// data; nothing can change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    data: ManifestData,
}

impl std::ops::Deref for Manifest {
    type Target = ManifestData;

    fn deref(&self) -> &ManifestData {
        &self.data
    }
}

impl Manifest {
    /// The manifest from its bytes, with every rule checked. The signatures
    /// are not: see [`crate::package`].
    pub fn parse(bytes: &[u8]) -> Result<Manifest> {
        require(!bytes.is_empty() && bytes.len() <= MAX_MANIFEST, || text!("the manifest is empty or larger than 1 MiB"))?;
        let why = |e: serde_json::Error| bad(text!("the manifest cannot be read: {why}", why = text::clean_line(&e.to_string(), 200)));
        let value: Value = serde_json::from_slice(bytes).map_err(why)?;
        walk(&value)?;
        // Also refuses a name twice in an object, and numbers that are not
        // whole or are above 2^53.
        require(jcs::canonicalize(&value).is_ok_and(|c| c == bytes), || text!("the manifest is not canonical JSON"))?;
        let data: ManifestData = serde_json::from_value(value.clone()).map_err(why)?;
        // serde also reads a list where an object stands; one form only.
        require(serde_json::to_value(&data).is_ok_and(|v| v == value), || text!("the manifest is not in the expected form"))?;
        data.check()?;
        Ok(Manifest { data })
    }

    /// The identity of a plugin: `sha384:<hex>` of the manifest bytes.
    pub fn digest(bytes: &[u8]) -> String {
        format!("sha384:{}", koval_provenance::hex(&sha384(bytes)))
    }
}

impl ManifestData {
    /// The canonical bytes, after all rules.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let bytes = jcs::to_canonical(self).map_err(|_| bad(text!("the manifest is not canonical JSON")))?;
        Manifest::parse(&bytes)?;
        Ok(bytes)
    }

    /// This data as a checked manifest.
    pub fn to_checked(&self) -> Result<Manifest> {
        Manifest::parse(&self.to_bytes()?)
    }

    /// The length of the one zip this file list allows.
    pub fn zip_length(&self) -> u64 {
        crate::zip::length(self.files.iter().map(|f| (f.path.as_str(), f.bytes)))
    }

    pub fn permission(&self, name: &str) -> bool {
        self.permissions.iter().any(|p| p.name == name)
    }

    fn check(&self) -> Result<()> {
        require(self.format == u64::from(FORMAT), || text!("this version of KOVAL reads format 1 only"))?;
        require(self.protocol == PROTOCOL, || text!("this version of KOVAL speaks protocol 0 only"))?;
        require(is_id(&self.id), || text!("the id of the plugin is not a plain name: {value}", value = shown(&self.id)))?;
        require(!is_reserved(&self.id), || text!("the id {value} is reserved", value = shown(&self.id)))?;
        require(is_version(&self.version, 3..=3), || text!("the version is not three numbers such as 1.2.3"))?;
        words(&self.name, 64)?;
        words(&self.summary, 200)?;
        words(&self.license, 64)?;
        require(is_id(&self.publisher), || text!("the publisher id is not a plain name"))?;
        require(is_time(&self.created), || text!("created is not a time such as 2026-12-24T00:00:00Z"))?;
        self.check_signers()?;
        self.check_files()?;
        self.check_kind()?;
        self.check_permissions()?;
        self.check_destinations()?;
        self.check_api()?;
        self.check_renderers()?;
        self.function.check(&self.api)
    }

    fn check_signers(&self) -> Result<()> {
        let two = self.signers.len() == 2 && self.signers.iter().zip(Algorithm::ALL).all(|(s, a)| s.alg == a.id());
        require(two, || text!("the signers are one ML-DSA-87 key and then one SLH-DSA-SHA2-256s key"))?;
        let ids = self.signers.iter().zip(Algorithm::ALL).all(|(s, a)| {
            let hex = s.keyid.strip_prefix(&format!("koval:{}:sha384:", a.short()));
            hex.is_some_and(is_sha384)
        });
        require(ids, || text!("a key id of the signers does not fit its algorithm"))
    }

    fn check_files(&self) -> Result<()> {
        require(!self.files.is_empty() && self.files.len() <= MAX_FILES, || text!("a plugin holds 1 to {max} files", max = MAX_FILES))?;
        let mut paths: HashSet<&str> = HashSet::new();
        let mut last = "";
        for f in &self.files {
            require(is_path(&f.path), || text!("not an allowed file name: {value}", value = shown(&f.path)))?;
            require(f.path.as_str() > last, || text!("the files are not sorted or one is listed twice: {value}", value = shown(&f.path)))?;
            last = &f.path;
            paths.insert(&f.path);
            require(f.bytes <= MAX_ZIP, || text!("a file is too large: {value}", value = shown(&f.path)))?;
            require(is_sha384(&f.sha384), || text!("not a SHA-384 digest: {value}", value = shown(&f.path)))?;
            let lang = f.lang.as_deref();
            let fits = match f.role {
                Role::Docs => lang.is_some_and(|l| is_lang(l) && f.path == format!("docs/{l}.md")),
                Role::Texts => lang.is_some_and(|l| is_lang(l) && l != "en" && f.path == format!("lang/{l}.po")),
                // Below docs/ and lang/ everything is a checked text.
                _ => lang.is_none() && !f.path.starts_with("docs/") && !f.path.starts_with("lang/"),
            };
            require(fits, || text!("documentation is docs/<lang>.md, a translation lang/<lang>.po, and no other file names a language: {value}", value = shown(&f.path)))?;
            if matches!(f.role, Role::Docs | Role::Texts) {
                require(f.bytes <= MAX_TEXT_FILE, || text!("a documentation or translation file is larger than 1 MiB: {value}", value = shown(&f.path)))?;
            }
        }
        for p in &paths {
            for (i, _) in p.match_indices('/') {
                require(!paths.contains(&p[..i]), || text!("a file is also the folder of another: {value}", value = shown(&p[..i])))?;
            }
        }
        require(paths.contains("docs/en.md") && self.files.iter().any(|f| f.path == "docs/en.md" && f.role == Role::Docs), || {
            text!("the English documentation docs/en.md is missing")
        })?;
        require(self.zip_length() <= MAX_ZIP, || text!("the files are together larger than 2 GiB"))
    }

    fn check_kind(&self) -> Result<()> {
        use PluginKind::*;
        let kind = self.kind;
        let part = |present: bool, wanted: bool, field: &str| {
            require(present == wanted, || {
                if wanted {
                    text!("this kind of plugin needs the field {field}", field)
                } else {
                    text!("this kind of plugin has no field {field}", field)
                }
            })
        };
        part(self.language.is_some(), kind == Language, "language")?;
        part(self.provides.is_some(), kind == CompilerPass, "provides")?;
        part(self.scanner.is_some(), kind == Scanner, "scanner")?;
        part(self.settings.is_some(), kind == Notifier, "settings")?;
        let runs = kind != CompilerPass;
        part(self.entry.is_some(), runs, "entry")?;
        part(self.commands.is_some(), runs, "commands")?;
        part(self.resources.is_some(), runs, "resources")?;

        let count = |role| self.files.iter().filter(|f| f.role == role).count();
        require(count(Role::Rootfs) == usize::from(runs), || text!("a plugin that runs has exactly one root image, a compiler pass none"))?;
        require((count(Role::Drive) > 0) != runs, || text!("a compiler pass has a drive file, no other kind has one"))?;
        require(count(Role::Drive) <= MAX_DRIVES, || text!("a compiler pass has at most {max} drives", max = MAX_DRIVES))?;

        if let Some(entry) = &self.entry {
            require(entry.strip_prefix('/').is_some_and(is_path), || text!("entry is not a plain absolute path"))?;
        }
        if let Some(c) = &self.commands {
            let c: Vec<&str> = c.iter().map(String::as_str).collect();
            let fits = match kind {
                Language => c == ["build"],
                Scanner => c == ["scan"] || c == ["scan", "answer"],
                Notifier => c == ["notify"],
                CompilerPass => false,
            };
            require(fits, || text!("the commands do not fit the kind of the plugin"))?;
        }
        if let Some(r) = &self.resources {
            require((1..=1 << 20).contains(&r.min_memory_mib) && (1..=86_400).contains(&r.default_timeout_secs), || text!("the resources are out of range"))?;
        }
        if let Some(l) = &self.language {
            check_language(l)?;
        }
        if let Some(h) = &self.provides {
            require(!h.is_empty(), || text!("provides is empty"))?;
            check_hooks(h)?;
        }
        if let Some(s) = &self.scanner {
            require(!s.file_types.is_empty(), || text!("a scanner names the file types it reads"))?;
            list(s.file_types.iter().map(String::as_str), 32)?;
            s.file_types.iter().try_for_each(|t| name(t))?;
        }
        if let Some(s) = &self.settings {
            require(s.len() <= 32, || text!("a list is longer than {max} entries", max = 32))?;
            for (key, setting) in s {
                name(key)?;
                words(&setting.name, 64)?;
            }
        }
        Ok(())
    }

    fn check_permissions(&self) -> Result<()> {
        use PluginKind::*;
        list(self.permissions.iter().map(|p| p.name.as_str()), 32)?;
        for p in &self.permissions {
            let n = p.name.as_str();
            let fits = match self.kind {
                Language => matches!(n, "source.read" | "hardware.read" | "output.write"),
                CompilerPass => n == "hardware.read" || n.strip_prefix("change.build:").is_some_and(is_id),
                Scanner => matches!(n, "artifact.read" | "hardware.read" | "findings.write"),
                Notifier => matches!(n, "job.event" | "send"),
            };
            require(fits, || text!("this kind of plugin may not ask for the permission {value}", value = shown(n)))?;
            words(&p.why, 300)?;
        }
        let changes = self.permissions.iter().any(|p| p.name.starts_with("change.build:"));
        require(changes || self.kind != CompilerPass, || text!("a compiler pass says which builds it changes"))?;
        match &self.hardware_profile_versions {
            Some(v) => {
                require(self.permission("hardware.read") && !v.is_empty(), || text!("hardware_profile_versions belongs to the permission hardware.read"))?;
                list(v.iter().map(String::as_str), 16)?;
                require(v.iter().all(|x| number(x)), || text!("a hardware profile version is a number"))
            }
            None => require(!self.permission("hardware.read"), || text!("hardware_profile_versions belongs to the permission hardware.read")),
        }
    }

    fn check_destinations(&self) -> Result<()> {
        require(self.sends_to.is_empty() || self.permission("send"), || text!("servers are listed without the permission send"))?;
        require(self.sends_to.len() <= 32, || text!("a list is longer than {max} entries", max = 32))?;
        let setting = |key: &str, kind| self.settings.as_ref().and_then(|s| s.get(key)).is_some_and(|s| s.kind == kind);
        let server = |d: &Destination| (d.host.clone(), d.host_from_setting.clone(), d.port);
        let mut described: Vec<(_, &str, String)> = Vec::new();
        let mut secrets = BTreeMap::new();
        for d in &self.sends_to {
            // A prefix ends at a `/`: `/a` holds `/a/b`, not `/ab`.
            let prefix = format!("{}/", d.path_prefix.trim_end_matches('/'));
            for m in &d.methods {
                let at = server(d);
                let twice = described.iter().any(|(s, n, p)| *s == at && *n == m && (p.starts_with(&prefix) || prefix.starts_with(p.as_str())));
                require(!twice, || text!("a server, method and path are described twice"))?;
                described.push((at, m, prefix.clone()));
            }
            if let Some(h) = &d.secret_header {
                let first = secrets.entry(h.setting.as_str()).or_insert_with(|| server(d));
                require(*first == server(d), || text!("the secret {value} is for two servers", value = shown(&h.setting)))?;
            }
            match (&d.host, &d.host_from_setting) {
                (Some(h), None) => require(is_host(h), || text!("not an exact server name: {value}", value = shown(h)))?,
                (None, Some(s)) => require(setting(s, SettingType::Host), || text!("there is no host setting {value}", value = shown(s)))?,
                _ => return Err(bad(text!("a server is named either by host or by host_from_setting"))),
            }
            require(d.port > 0, || text!("port 0 is not a port"))?;
            require(!d.methods.is_empty(), || text!("a server has no methods"))?;
            list(d.methods.iter().map(String::as_str), 5)?;
            require(d.methods.iter().all(|m| ["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&m.as_str())), || text!("an unknown method"))?;
            require(is_path_prefix(&d.path_prefix), || text!("not an allowed path prefix: {value}", value = shown(&d.path_prefix)))?;
            if let Some(q) = &d.query {
                list(q.iter().map(String::as_str), 32)?;
                q.iter().try_for_each(|n| name(n))?;
            }
            words(&d.data, 500)?;
            if let Some(h) = &d.secret_header {
                let token = !h.name.is_empty() && h.name.len() <= 64 && h.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                let own = ["host", "content-length", "content-type", "transfer-encoding", "connection", "upgrade", "te", "trailer"];
                require(token && !own.contains(&h.name.to_ascii_lowercase().as_str()), || text!("not an allowed header name: {value}", value = shown(&h.name)))?;
                require(setting(&h.setting, SettingType::Secret), || text!("there is no secret setting {value}", value = shown(&h.setting)))?;
            }
        }
        Ok(())
    }

    fn check_api(&self) -> Result<()> {
        list(self.api.actions.iter().map(|a| a.name.as_str()), 64)?;
        let prefix = format!("{}.", self.id);
        for a in &self.api.actions {
            let own = a.name.len() <= 128 && a.name.strip_prefix(&prefix).is_some_and(|rest| rest.split('.').all(is_name));
            require(own, || text!("the name of an action begins with the id of the plugin: {value}", value = shown(&a.name)))?;
            list(a.suggest.iter().map(String::as_str), 3)?;
            let bundle = a.suggest.iter().all(|s| ["koval-read", "koval-build", "koval-admin"].contains(&s.as_str()));
            require(bundle, || text!("an unknown bundle is suggested"))?;
            words(&a.text, 200)?;
        }
        list(self.api.routes.iter().map(|r| r.id.as_str()), 64)?;
        let mut places: Vec<(&str, Vec<&str>)> = Vec::new();
        for r in &self.api.routes {
            name(&r.id)?;
            self.check_route(r)?;
            // Two names of a parameter would still be one place.
            let shape: Vec<&str> = r.path.split('/').map(|s| if s.starts_with('{') { "{}" } else { s }).collect();
            for (method, other) in &places {
                // Two routes that one request fits have the same shape and
                // two methods.
                let fits = other.len() == shape.len() && other.iter().zip(&shape).all(|(a, b)| a == b || *a == "{}" || *b == "{}");
                require(!fits || (other == &shape && *method != r.method), || text!("two routes fit the same request: {value}", value = shown(&r.path)))?;
            }
            places.push((&r.method, shape));
        }
        Ok(())
    }

    fn check_route(&self, r: &Route) -> Result<()> {
        let at = || shown(&r.id);
        let mut params = Vec::new();
        let segment = |p: &str| {
            !p.is_empty() && p.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        };
        let shape = r.path.len() <= 200
            && r.path.strip_prefix('/').is_some_and(|rest| {
                rest.split('/').count() <= 8
                    && rest.split('/').all(|s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                        Some(p) => {
                            params.push(p);
                            is_name(p)
                        }
                        None => segment(s),
                    })
            });
        require(shape, || text!("not an allowed path of a route: {value}", value = shown(&r.path)))?;
        // The only parameter is the job, and the core must know it is one.
        let expected: Vec<&str> = r.job_access.iter().map(|j| j.param.as_str()).collect();
        require(params == expected, || text!("route {route}: a parameter of the path is the job of job_access, named once", route = at()))?;
        require(!r.needs.is_empty(), || text!("route {route} names no action", route = at()))?;
        unique(r.needs.iter().map(String::as_str))?;
        for n in &r.needs {
            let action = self.api.actions.iter().find(|a| &a.name == n);
            let action = action.ok_or_else(|| bad(text!("route {route} needs an action that is not declared", route = at())))?;
            let scope_fits = match r.answer {
                Answer::File => action.scope == Scope::Global,
                _ => r.job_access.is_none() || action.scope != Scope::Global,
            };
            require(scope_fits, || text!("route {route}: the scope of its action does not fit", route = at()))?;
        }
        if let Some(j) = &r.job_access {
            let fits = j.action == "job.read" || (j.action == "artifact.read" && self.permission("artifact.read"));
            require(fits, || text!("route {route}: job_access is job.read, or artifact.read for a plugin that has this permission", route = at()))?;
        }
        let method = match r.answer {
            Answer::File => {
                let file = r.file.as_deref().is_some_and(|f| self.files.iter().any(|e| e.path == f && e.role == Role::Data));
                require(file && r.select.is_none() && r.job_access.is_none(), || text!("route {route}: a file route names a data file of the package and no job", route = at()))?;
                r.method == "GET"
            }
            Answer::Result => {
                let results = matches!(self.kind, PluginKind::Language | PluginKind::Scanner);
                require(results && r.file.is_none() && r.job_access.is_some(), || text!("route {route}: a result route is about a job of a language or scanner", route = at()))?;
                r.method == "GET"
            }
            Answer::Run => {
                let answers = self.commands.as_ref().is_some_and(|c| c.iter().any(|c| c == "answer"));
                require(answers && r.file.is_none() && r.select.is_none(), || text!("route {route}: run needs the command answer", route = at()))?;
                r.method == "GET" || r.method == "POST"
            }
        };
        require(method, || text!("route {route}: an unknown or unfitting method", route = at()))?;
        if let Some(s) = &r.select {
            require(s.len() <= 200 && s.strip_prefix('/').is_some_and(|s| s.split('/').all(is_name)), || text!("route {route}: select is not a plain JSON pointer", route = at()))?;
        }
        if let Some(l) = &r.limits {
            let within = |v: Option<u64>, max| v.is_none_or(|v| (1..=max).contains(&v));
            require(within(l.timeout_secs, 3600) && within(l.request_kib, 1024) && within(l.answer_kib, 1024), || text!("route {route}: a limit is above the limit of the core", route = at()))?;
        }
        Ok(())
    }

    fn check_renderers(&self) -> Result<()> {
        let Some(renderers) = &self.renderers else { return Ok(()) };
        list(renderers.iter().map(|r| r.id.as_str()), 8)?;
        for r in renderers {
            require(is_id(&r.id) && is_id(&r.plugin.id), || text!("not a plain name: {value}", value = shown(&r.id)))?;
            require(is_version(&r.min_version, 2..=3) && is_version(&r.plugin.version, 2..=3), || text!("the version of a renderer is not numbers such as 1.2"))?;
            require(is_address(&r.plugin.at), || text!("where a renderer comes from is https://, a server name and a plain path"))?;
        }
        Ok(())
    }
}

fn is_sha384(s: &str) -> bool {
    s.len() == 96 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_lang(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
}

fn check_hooks(hooks: &[Hook]) -> Result<()> {
    require(hooks.len() <= 16, || text!("a list is longer than {max} entries", max = 16))?;
    unique(hooks.iter().map(|h| h.llvm.as_str()))?;
    require(hooks.iter().all(|h| h.interface == "llvm-pass" && number(&h.llvm)), || text!("the only hook is llvm-pass with an LLVM number"))
}

fn check_language(l: &Language) -> Result<()> {
    require(!l.detect.is_empty(), || text!("a language says which files show its projects"))?;
    list(l.detect.iter().map(|d| d.file.as_str()), 32)?;
    for d in &l.detect {
        let plain = d.file.len() <= 64 && d.file.starts_with(|c: char| c.is_ascii_alphanumeric()) && d.file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        require(plain, || text!("detect names a plain file: {value}", value = shown(&d.file)))?;
        d.refuse.as_ref().map_or(Ok(()), |r| words(r, 200))?;
    }
    require(!l.targets.is_empty(), || text!("a language names its targets"))?;
    list(l.targets.iter().map(String::as_str), 16)?;
    let triple = |t: &str| (3..=4).contains(&t.split('-').count()) && t.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.'));
    require(l.targets.iter().all(|t| t.len() <= 64 && triple(t)), || text!("a target is not a target triple"))?;
    require(["cflags", "rustflags"].contains(&l.flags.as_str()), || text!("flags is cflags or rustflags"))?;
    require(["none", "cargo"].contains(&l.fetch.as_str()), || text!("fetch is none or cargo"))?;
    require(["auto", "on", "off", "scan"].contains(&l.pass_default.as_str()), || text!("pass_default is auto, on, off or scan"))?;
    for n in [&l.cache_values, &l.pgo].into_iter().flatten() {
        name(n)?;
    }
    if let Some(h) = &l.hooks {
        check_hooks(h)?;
    }
    if let Some(o) = &l.options {
        require(o.len() <= 32, || text!("a list is longer than {max} entries", max = 32))?;
        for (key, v) in o {
            name(key)?;
            require(v.kind == "strings" && (1..=1024).contains(&v.max_items), || text!("an option is a list of at most 1024 strings"))?;
        }
    }
    Ok(())
}
