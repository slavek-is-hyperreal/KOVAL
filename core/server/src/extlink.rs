//! SWARog Ext, layer link: rules that replace a linked function X by an
//! implementation Y in C/C++ builds (`koval.toml [swarog_ext] link`).
//! Design: `plugins/swarog/docs/rules.md` (format) and `docs/koval-toml.md` (use).
//!
//! - The rules are `plugins/swarog/rules/link/*.automagicon` with their sources,
//!   compiled into the server. `automagicon.py link` compiles the same files
//!   to the same plan (a test compares the two).
//! - A `replace` rule: the guest compiles Y (`__wrap_<X>`) before the build,
//!   the host adds `-Wl,--wrap=<X>` and the object to `LDFLAGS` and the
//!   rule's `-fno-builtin-<X>` to `CFLAGS`. The oracle (a driver of a kind
//!   Koval knows) runs in the same VM before the project's code: it calls X
//!   and Y on inputs the host made, and the host compares both with its own
//!   reference.
//! - A `detect` rule changes nothing; its call sites are listed.
//! - After the build the host lists, in every returned binary, the calls
//!   that reach Y and those that still reach X (`extlink_sites`), and checks
//!   that the Y in the binary is the code the oracle tested. Calls inside
//!   shared libraries are never redirected; the guest lists which of the
//!   libraries import X (a claim).
//!
//! Trust: the binaries are judged on the host. The oracle's output and the
//! library list come from the VM that also ran the project's build, so they
//! are claims, like the time-travel results.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::extlink_sites::{self, FileSites, Site};

/// The oracle failed or gave no verdict.
pub const CODE_ORACLE: &str = "KV-B0009";
/// Calls in a returned binary still reach a replaced function.
pub const CODE_NOT_REDIRECTED: &str = "KV-B0010";
/// Results subdirectory of the guest's output (never packed).
pub const RESULTS_DIR: &str = ".koval-ext";
/// Guest directory of the compiled replacements.
pub const GUEST_OBJ_DIR: &str = "/run/in/koval-ext";
/// Guest exit status of `guest-ext-link.sh prepare` when an oracle did not
/// pass: the build is not started.
pub const ORACLE_EXIT: i32 = 6;
/// Extra seconds for the VM run (compiling and running the oracles).
pub const EXTRA_TIMEOUT_SECS: u64 = 300;

/// The rule files and their sources, compiled in.
pub const RULE_FILES: &[(&str, &str)] = &[("libc.automagicon", include_str!("../../../plugins/swarog/rules/link/libc.automagicon"))];
pub const RULE_SOURCES: &[(&str, &str)] = &[
    ("src/ct_memcmp.c", include_str!("../../../plugins/swarog/rules/link/src/ct_memcmp.c")),
    ("oracle/cmp3.c", include_str!("../../../plugins/swarog/rules/link/oracle/cmp3.c")),
];

const MAX_RULES: usize = 16;
const MAX_RESULT_BYTES: u64 = 1 << 20;
const MAX_LIBS_BYTES: u64 = 256 << 10;
const MAX_BINARY_BYTES: u64 = 512 << 20;

// ---- rule files --------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: String,
    version: u32,
    #[allow(dead_code)]
    description: Option<String>,
    rules: Vec<RawRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    id: String,
    layer: String,
    #[serde(rename = "match")]
    matches: RawMatch,
    when: When,
    action: Action,
    replace: Option<RawReplace>,
    oracle: Option<RawOracle>,
    reason: Option<String>,
    #[allow(dead_code)]
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMatch {
    symbols: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReplace {
    method: String,
    source: String,
    cflags: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOracle {
    driver: String,
    source: String,
    checks: Vec<Check>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub targets: Vec<String>,
    pub languages: Vec<String>,
    pub libc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Replace,
    Detect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Compare {
    Exact,
    Sign,
    Zero,
}

impl Compare {
    /// Whether two results of the function agree under its contract.
    pub fn agree(self, a: i32, b: i32) -> bool {
        match self {
            Compare::Exact => a == b,
            Compare::Sign => a.signum() == b.signum(),
            Compare::Zero => (a == 0) == (b == 0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub symbol: String,
    pub compare: Compare,
}

/// A file of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleFile {
    pub path: String,
    pub sha256: String,
    #[serde(skip)]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Oracle {
    pub driver: String,
    pub checks: Vec<Check>,
    pub source: RuleFile,
}

/// A compiled link rule. Serialized like `automagicon.py link`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkRule {
    pub id: String,
    pub action: Action,
    pub symbols: Vec<String>,
    pub when: When,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cflags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ldflags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<RuleFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oracle: Option<Oracle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{:02x}", x)).collect()
}

fn valid_symbol(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// Parses and checks link rule files (`(name, text)`) whose files are in
/// `sources` (`(path relative to the rule file, text)`). The checks are
/// those of `automagicon.py` that matter for applying a rule; the schema
/// itself is checked by that tool (`ctest -R swarog-rules`).
pub fn load(files: &[(&str, &str)], sources: &[(&str, &str)]) -> Result<Vec<LinkRule>, String> {
    let file = |p: &str, what: &str| -> Result<RuleFile, String> {
        let text = sources.iter().find(|(n, _)| *n == p).map(|(_, t)| t.to_string()).ok_or_else(|| format!("{}: file {} not found", what, p))?;
        Ok(RuleFile { path: p.to_string(), sha256: sha256_hex(text.as_bytes()), text })
    };
    let mut out: Vec<LinkRule> = Vec::new();
    for (name, text) in files {
        let f: RawFile = serde_json::from_str(text).map_err(|e| format!("{}: {}", name, e))?;
        if f.format != "automagicon" || f.version != 0 {
            return Err(format!("{}: not an automagicon version 0 file", name));
        }
        for r in f.rules {
            let at = |m: String| format!("{}: rule '{}': {}", name, r.id, m);
            if r.layer != "link" {
                return Err(at(format!("layer {:?} in a link rule file", r.layer)));
            }
            let syms = r.matches.symbols;
            if syms.is_empty() || !syms.iter().all(|s| valid_symbol(s)) {
                return Err(at("match.symbols: invalid".into()));
            }
            if out.iter().any(|o| o.id == r.id) {
                return Err(at("the id is already used".into()));
            }
            let mut rule = LinkRule { id: r.id.clone(), action: r.action, symbols: syms.clone(), when: r.when, cflags: None, ldflags: None, source: None, oracle: None, reason: None };
            match (r.action, r.replace, r.oracle) {
                (Action::Replace, Some(rep), Some(o)) => {
                    if rep.method != "wrap" {
                        return Err(at(format!("replace.method: '{}' is not implemented (implemented: wrap)", rep.method)));
                    }
                    let src = file(&rep.source, "replace.source").map_err(at)?;
                    for s in &syms {
                        if !src.text.contains(&format!("__wrap_{}(", s)) {
                            return Err(at(format!("replace.source: {} does not define __wrap_{}", rep.source, s)));
                        }
                    }
                    let cflags = rep.cflags.unwrap_or_default();
                    if let Some(c) = cflags.iter().find(|c| !c.strip_prefix("-fno-builtin-").is_some_and(|n| syms.iter().any(|s| s == n))) {
                        return Err(at(format!("replace.cflags: {} is not -fno-builtin-<a symbol of the rule>", c)));
                    }
                    let mut checked: Vec<&str> = o.checks.iter().map(|c| c.symbol.as_str()).collect();
                    checked.sort();
                    let mut want: Vec<&str> = syms.iter().map(|s| s.as_str()).collect();
                    want.sort();
                    if checked != want {
                        return Err(at(format!("oracle.checks: must check exactly the symbols {}", syms.join(", "))));
                    }
                    if o.driver != "cmp3" {
                        return Err(at(format!("oracle.driver: unknown driver {:?}", o.driver)));
                    }
                    rule.cflags = Some(cflags);
                    rule.ldflags = Some(syms.iter().map(|s| format!("-Wl,--wrap={}", s)).collect());
                    rule.source = Some(src);
                    rule.oracle = Some(Oracle { driver: o.driver, checks: o.checks, source: file(&o.source, "oracle.source").map_err(at)? });
                }
                (Action::Replace, _, _) => return Err(at("a replace rule needs replace and oracle".into())),
                // A rule without an oracle never rewrites: detect has neither.
                (Action::Detect, None, None) => rule.reason = Some(r.reason.ok_or_else(|| at("a detect rule needs a reason".into()))?),
                (Action::Detect, _, _) => return Err(at("a detect rule has no replace and no oracle".into())),
            }
            if rule.action == Action::Replace {
                for s in &rule.symbols {
                    if let Some(o) = out.iter().find(|o| o.action == Action::Replace && o.symbols.contains(s)) {
                        return Err(at(format!("symbol '{}' is already replaced by rule '{}'", s, o.id)));
                    }
                }
            }
            out.push(rule);
        }
    }
    Ok(out)
}

/// The compiled-in rules.
pub fn builtin() -> Vec<LinkRule> {
    load(RULE_FILES, RULE_SOURCES).expect("compiled-in link rules")
}

// ---- koval.toml ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnUnredirected {
    Error,
    Warn,
}

/// A validated `[swarog_ext]` table with at least one link rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Policy {
    /// Rule ids, in the order given.
    pub link: Vec<String>,
    pub on_unredirected: OnUnredirected,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawTable {
    link: Option<Vec<String>>,
    on_unredirected: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawToml {
    swarog_ext: Option<RawTable>,
}

fn err(m: impl std::fmt::Display) -> String {
    format!("{}: koval.toml [swarog_ext]: {}", CODE_ORACLE, m)
}

/// Parses `[swarog_ext]` (a second parse of `koval.toml`). `Ok(None)`: no
/// table or no rules; nothing is ever enabled by default.
pub fn parse_policy(raw_toml: &str, rules: &[LinkRule]) -> Result<Option<Policy>, String> {
    let f: RawToml = toml::from_str(raw_toml).map_err(|e| err(e.message()))?;
    let Some(t) = f.swarog_ext else { return Ok(None) };
    let link = t.link.unwrap_or_default();
    if link.is_empty() {
        if t.on_unredirected.is_some() {
            return Err(err("on_unredirected needs link rules"));
        }
        return Ok(None);
    }
    if link.len() > MAX_RULES {
        return Err(err(format!("link: at most {} rules", MAX_RULES)));
    }
    for (i, id) in link.iter().enumerate() {
        if !rules.iter().any(|r| &r.id == id) {
            let known: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
            return Err(err(format!("link: unknown rule {:?} (known: {})", id.chars().take(64).collect::<String>(), known.join(", "))));
        }
        if link[..i].contains(id) {
            return Err(err(format!("link: {:?} is listed twice", id)));
        }
    }
    let on_unredirected = match t.on_unredirected.as_deref() {
        None | Some("error") => OnUnredirected::Error,
        Some("warn") => OnUnredirected::Warn,
        Some(o) => return Err(err(format!("on_unredirected: expected \"error\" or \"warn\", not {:?}", o.chars().take(32).collect::<String>()))),
    };
    Ok(Some(Policy { link, on_unredirected }))
}

// ---- plan --------------------------------------------------------------------

/// What one job does: the enabled rules (in the order of `koval.toml`) and
/// the oracle inputs.
#[derive(Debug, Clone)]
pub struct Plan {
    pub policy: Policy,
    pub rules: Vec<LinkRule>,
}

/// Checks the enabled rules against the job. `languages` are the source
/// languages of the build that rules can name (C/C++ builds mix both); none
/// means the build takes no link rules.
pub fn plan(policy: Policy, all: &[LinkRule], languages: &[&str], target: Option<&str>, in_vm: bool) -> Result<Plan, String> {
    if !in_vm {
        return Err(err("link rules run only in the Firecracker sandbox, not with KOVAL_SANDBOX=host-unsafe-dev"));
    }
    let target = target.unwrap_or("x86_64-unknown-linux-gnu");
    let mut rules = Vec::new();
    for id in &policy.link {
        let r = all.iter().find(|r| &r.id == id).ok_or_else(|| err(format!("unknown rule {:?}", id)))?;
        if !r.when.languages.iter().any(|l| languages.contains(&l.as_str())) {
            return Err(err(format!("rule {} applies to C/C++ builds only (languages: {})", id, r.when.languages.join(", "))));
        }
        if !r.when.targets.iter().any(|t| t == target) {
            return Err(err(format!("rule {} does not apply to the target {} (targets: {})", id, target, r.when.targets.join(", "))));
        }
        // The C image is Debian with glibc; the rule core knows no other libc.
        if r.when.libc != "glibc" {
            return Err(err(format!("rule {} needs libc {}", id, r.when.libc)));
        }
        rules.push(r.clone());
    }
    Ok(Plan { policy, rules })
}

impl Plan {
    fn replacing(&self) -> impl Iterator<Item = (usize, &LinkRule)> {
        self.rules.iter().enumerate().filter(|(_, r)| r.action == Action::Replace)
    }

    /// Text for the cache key: the rules (with the hashes of their files) and the policy.
    pub fn cache_string(&self) -> String {
        let rules: Vec<String> = self.rules.iter().map(|r| serde_json::to_string(r).unwrap_or_default()).collect();
        format!("link={:?};on_unredirected={:?};cases={}", rules, self.policy.on_unredirected, sha256_hex(&cmp3_encode(&cmp3_cases())))
    }

    /// Flags for the project's build: the rules' `-fno-builtin-*` (CFLAGS)
    /// and `--wrap` with the replacement objects (LDFLAGS). Detect rules add nothing.
    pub fn build_flags(&self) -> (Vec<String>, Vec<String>) {
        let (mut c, mut l) = (Vec::new(), Vec::new());
        for (i, r) in self.replacing() {
            c.extend(r.cflags.iter().flatten().cloned());
            l.extend(r.ldflags.iter().flatten().cloned());
            l.push(format!("{}/xl-{}.o", GUEST_OBJ_DIR, i));
        }
        (c, l)
    }

    /// Files for the control disk (`guest-ext-link.sh`): see that script.
    pub fn ctl_files(&self) -> Vec<(String, Vec<u8>)> {
        let nul = |items: Vec<String>| -> Vec<u8> { items.into_iter().flat_map(|s| s.into_bytes().into_iter().chain([0])).collect() };
        let mut files = Vec::new();
        let (mut idx, mut checks) = (Vec::new(), Vec::new());
        for (i, r) in self.replacing() {
            idx.push(i.to_string());
            files.push((format!("xl-{}.c", i), r.source.as_ref().map(|s| s.text.clone()).unwrap_or_default().into_bytes()));
            if let Some(o) = &r.oracle {
                files.push((format!("xl-{}-oracle.c", i), o.source.text.clone().into_bytes()));
                for c in &o.checks {
                    let mode = match c.compare {
                        Compare::Exact => "exact",
                        Compare::Sign => "sign",
                        Compare::Zero => "zero",
                    };
                    checks.extend([i.to_string(), c.symbol.clone(), o.driver.clone(), mode.to_string()]);
                }
            }
        }
        if !checks.is_empty() {
            let cases = cmp3_cases();
            files.push(("xl-cases-cmp3.bin".to_string(), cmp3_encode(&cases)));
            // The reference results: the guest stops before the build on a
            // difference (the server judges the outputs itself as well).
            let expect: String = cases.iter().map(|c| format!("{}\n", cmp3_reference(c))).collect();
            files.push(("xl-cases-cmp3.expect".to_string(), expect.into_bytes()));
        }
        let symbols: Vec<String> = self.rules.iter().flat_map(|r| r.symbols.iter().cloned()).collect();
        files.push(("xl-rules".to_string(), nul(idx)));
        files.push(("xl-checks".to_string(), nul(checks)));
        files.push(("xl-symbols".to_string(), nul(symbols)));
        files
    }
}

// ---- oracle driver cmp3: int f(const void *, const void *, size_t) ---------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub a: Vec<u8>,
    pub b: Vec<u8>,
    pub off_a: u8,
    pub off_b: u8,
}

/// The inputs: every length up to 72 with the buffers equal and with one
/// difference at the start, the middle and the end, for byte pairs that
/// tell signed from unsigned bytes, a later difference of the opposite
/// sign, long buffers, and random ones; at all alignments below 16.
pub fn cmp3_cases() -> Vec<Case> {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut out = Vec::new();
    let push = |a: Vec<u8>, b: Vec<u8>, out: &mut Vec<Case>| {
        let k = out.len();
        out.push(Case { a, b, off_a: (k % 16) as u8, off_b: (k * 7 % 16) as u8 });
    };
    const PAIRS: [(u8, u8); 7] = [(0x00, 0x01), (0x01, 0x00), (0x7f, 0x80), (0x80, 0x7f), (0x00, 0xff), (0xff, 0x00), (0x41, 0x61)];
    let lens = (0..=72).chain([255, 256, 1000, 4095, 4096, 65536]);
    for n in lens {
        let a: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
        push(a.clone(), a.clone(), &mut out);
        if n == 0 {
            continue;
        }
        let mut at = vec![0, n / 2, n - 1];
        at.dedup();
        for &(x, y) in if n > 72 { &PAIRS[2..4] } else { &PAIRS[..] } {
            for &p in &at {
                let (mut a2, mut b2) = (a.clone(), a.clone());
                a2[p] = x;
                b2[p] = y;
                if p + 1 < n {
                    // a later difference of the opposite sign must not count
                    a2[n - 1] = y;
                    b2[n - 1] = x;
                }
                push(a2, b2, &mut out);
            }
        }
    }
    for _ in 0..2000 {
        let n = (rnd() % 300) as usize;
        let a: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
        let mut b = a.clone();
        if n > 0 && rnd() % 4 != 0 {
            let p = (rnd() % n as u64) as usize;
            b[p] = rnd() as u8;
        }
        push(a, b, &mut out);
    }
    out
}

/// The input file of `oracle/cmp3.c`.
pub fn cmp3_encode(cases: &[Case]) -> Vec<u8> {
    let mut v = b"KXC1".to_vec();
    v.extend((cases.len() as u32).to_le_bytes());
    for c in cases {
        v.extend((c.a.len() as u32).to_le_bytes());
        v.extend([c.off_a, c.off_b]);
        v.extend(&c.a);
        v.extend(&c.b);
    }
    v
}

/// memcmp by its definition: the first differing bytes as unsigned char.
pub fn cmp3_reference(c: &Case) -> i32 {
    c.a.iter().zip(&c.b).find(|(x, y)| x != y).map_or(0, |(x, y)| *x as i32 - *y as i32)
}

/// Result of one oracle check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OracleResult {
    pub rule: String,
    pub symbol: String,
    pub driver: String,
    pub compare: Compare,
    pub cases: usize,
    pub cases_sha256: String,
    /// `pass`, `mismatch` or `no_verdict`.
    pub verdict: String,
    pub detail: Option<String>,
}

/// Judges a driver's output: one line `<X> <Y>` per case. X (the C
/// library) must agree with the reference, else there is no verdict; Y
/// must agree with the reference, else the rule is wrong.
pub fn judge_cmp3(cases: &[Case], cmp: Compare, text: &str) -> (String, Option<String>) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != cases.len() {
        return ("no_verdict".into(), Some(format!("{} results for {} cases", lines.len(), cases.len())));
    }
    for (i, (l, c)) in lines.iter().zip(cases).enumerate() {
        let mut it = l.split(' ');
        let (Some(x), Some(y), None) = (it.next().and_then(|v| v.parse::<i32>().ok()), it.next().and_then(|v| v.parse::<i32>().ok()), it.next()) else {
            return ("no_verdict".into(), Some(format!("case {}: malformed result line", i)));
        };
        let want = cmp3_reference(c);
        let first = c.a.iter().zip(&c.b).position(|(p, q)| p != q);
        let what = || format!("case {} (n = {}, first difference at {:?}, alignment {}/{}): reference {}, library {}, replacement {}", i, c.a.len(), first, c.off_a, c.off_b, want, x, y);
        if !cmp.agree(want, x) {
            return ("no_verdict".into(), Some(format!("the C library disagrees with the reference in {}", what())));
        }
        if !cmp.agree(want, y) {
            return ("mismatch".into(), Some(what()));
        }
    }
    ("pass".into(), None)
}

// ---- report --------------------------------------------------------------------

/// Sites of one rule in one returned binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BinarySites {
    pub file: String,
    pub stripped: bool,
    pub symbols: Vec<extlink_sites::SymbolSites>,
    /// Shared libraries of the binary that call a symbol of the rule
    /// themselves (guest claim): those calls are never redirected.
    pub libraries: Vec<LibraryUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryUse {
    pub library: String,
    pub symbol: String,
}

/// One enabled rule in the build record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleReport {
    pub id: String,
    pub action: Action,
    pub symbols: Vec<String>,
    /// Hashes of the rule's files (replacement, oracle driver).
    pub files: Vec<RuleFile>,
    pub cflags: Vec<String>,
    pub ldflags: Vec<String>,
    pub oracle: Vec<OracleResult>,
    /// Returned binaries that call a symbol of the rule.
    pub binaries: Vec<BinarySites>,
    /// Calls that reach the replacement (`replace`) or the listed function (`detect`).
    pub sites: usize,
    /// Calls of a replaced function that `--wrap` could not redirect.
    pub sites_not_redirected: usize,
}

/// `build_metadata.swarog_ext`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub policy: Policy,
    pub rules: Vec<RuleReport>,
    pub warnings: Vec<String>,
}

fn read_small(p: &Path, max: u64) -> Option<String> {
    let m = std::fs::symlink_metadata(p).ok()?;
    if !m.is_file() || m.len() > max {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

/// Strict parse of the guest's `libs` claims: `program\tlibrary\tsymbol`.
fn parse_libs(text: &str, symbols: &[String]) -> Result<Vec<(String, LibraryUse)>, String> {
    let name_ok = |s: &str| !s.is_empty() && s.len() <= 255 && !s.contains('/') && s.chars().all(|c| c.is_ascii_graphic());
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let f: Vec<&str> = l.split('\t').collect();
        match f[..] {
            [p, lib, s] if p.split('/').all(name_ok) && name_ok(lib) && symbols.iter().any(|x| x == s) => out.push((p.to_string(), LibraryUse { library: lib.to_string(), symbol: s.to_string() })),
            _ => return Err(format!("line {}: malformed", i + 1)),
        }
    }
    Ok(out)
}

fn site_text(s: &Site) -> String {
    format!("{} in {} ({})", s.address, s.function.as_deref().unwrap_or("?"), s.via)
}

/// The oracle results of rule `i` and the replacement code each driver ran.
type OracleRun = (Vec<OracleResult>, BTreeMap<String, Vec<u8>>);

/// Judges the oracle outputs of one rule: the driver's output against the
/// server's reference, and the driver itself. `Err` when a check did not pass.
fn judge_oracles(i: usize, r: &LinkRule, res: &Path, cases: &[Case], cases_sha: &str) -> Result<OracleRun, String> {
    let mut results = Vec::new();
    let mut tested_code: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (o, c) in r.oracle.iter().flat_map(|o| o.checks.iter().map(move |c| (o, c))) {
        let stem = format!("oracle-{}-{}", i, c.symbol);
        let status = read_small(&res.join(format!("{}.status", stem)), 64).unwrap_or_default();
        let (verdict, detail) = if status.trim() != "0" {
            ("no_verdict".to_string(), Some(format!("the driver did not run to the end (status {:?}); see the job log", status.trim().chars().take(32).collect::<String>())))
        } else {
            match read_small(&res.join(format!("{}.txt", stem)), MAX_RESULT_BYTES) {
                Some(t) => judge_cmp3(cases, c.compare, &t),
                None => ("no_verdict".to_string(), Some("no results".to_string())),
            }
        };
        // The driver must call the library's function and the replacement.
        let drv = std::fs::read(res.join(format!("driver-{}-{}", i, c.symbol))).ok();
        let drv = drv.as_deref().and_then(|b| extlink_sites::analyze_elf(b, &[c.symbol.as_str()]));
        let (verdict, detail) = match drv {
            Some(d) if verdict == "pass" => {
                let s = &d.symbols[0];
                if !(s.imported && s.original > 0 && s.redirected > 0) {
                    ("no_verdict".to_string(), Some(format!("the driver does not call both {} of the C library and __wrap_{}", c.symbol, c.symbol)))
                } else {
                    tested_code.insert(c.symbol.clone(), d.wrapper_code.get(&c.symbol).cloned().unwrap_or_default());
                    (verdict, detail)
                }
            }
            None if verdict == "pass" => ("no_verdict".to_string(), Some("the driver program is missing or not an x86-64 ELF file".to_string())),
            _ => (verdict, detail),
        };
        if verdict != "pass" {
            return Err(format!(
                "rule {}: the oracle of {} ({:?}, {} cases) {}: {}",
                r.id,
                c.symbol,
                c.compare,
                cases.len(),
                if verdict == "mismatch" { "found a difference" } else { "gave no verdict" },
                detail.unwrap_or_default()
            ));
        }
        results.push(OracleResult { rule: r.id.clone(), symbol: c.symbol.clone(), driver: o.driver.clone(), compare: c.compare, cases: cases.len(), cases_sha256: cases_sha.to_string(), verdict, detail });
    }
    Ok((results, tested_code))
}

/// The job's error when the guest exit status is `ORACLE_EXIT`: names the
/// function and the first difference. `None` when every oracle passes: a
/// project's own build can end with the same status, and the job then fails
/// with its build log as any failed build does.
pub fn stopped_before_build(plan: &Plan, out_dir: &Path) -> Option<String> {
    let res = out_dir.join(RESULTS_DIR);
    let cases = cmp3_cases();
    let cases_sha = sha256_hex(&cmp3_encode(&cases));
    plan.replacing()
        .find_map(|(i, r)| judge_oracles(i, r, &res, &cases, &cases_sha).err())
        .map(|why| format!("{}: SWARog Ext link rules: stopped before the build: {}", CODE_ORACLE, why))
}

/// The job's error when a replacement did not compile (the guest says so in
/// its log before the build starts).
pub fn replacement_failed(guest_exit: Option<i32>, guest_log: &str) -> Option<String> {
    let line = guest_log.lines().find(|l| l.starts_with("swarog-ext: the replacement of rule") && l.contains("does not compile"))?;
    (guest_exit == Some(5)).then(|| format!("{}: SWARog Ext link rules: stopped before the build: {}", CODE_ORACLE, line.chars().take(200).collect::<String>()))
}

/// Reads the guest's results from a returned output directory, analyses
/// the returned binaries and decides. `Err` is the job's error message.
pub fn report_from_outputs(plan: &Plan, out_dir: &Path) -> Result<Report, String> {
    let res = out_dir.join(RESULTS_DIR);
    let fail = |code: &str, m: String| format!("{}: SWARog Ext link rules: {}", code, m);
    let cases = cmp3_cases();
    let cases_sha = sha256_hex(&cmp3_encode(&cases));
    let all_symbols: Vec<String> = plan.rules.iter().flat_map(|r| r.symbols.iter().cloned()).collect();
    let libs = match read_small(&res.join("libs"), MAX_LIBS_BYTES) {
        Some(t) => parse_libs(&t, &all_symbols).map_err(|e| fail(CODE_ORACLE, format!("library list rejected: {}", e)))?,
        None => return Err(fail(CODE_ORACLE, "the guest reported no library list (see the job log)".into())),
    };
    // The returned binaries and libraries (the files that are packed).
    let mut binaries: Vec<(String, FileSites)> = Vec::new();
    let sym_refs: Vec<&str> = all_symbols.iter().map(|s| s.as_str()).collect();
    for name in crate::outputs::files(out_dir)? {
        let p = out_dir.join(&name);
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if !m.is_file() || m.len() > MAX_BINARY_BYTES {
            continue;
        }
        let b = std::fs::read(&p).map_err(|e| e.to_string())?;
        if let Some(fs) = extlink_sites::analyze_elf(&b, &sym_refs) {
            binaries.push((name, fs));
        }
    }
    let mut report = Report { policy: plan.policy.clone(), rules: Vec::new(), warnings: Vec::new() };
    let mut not_redirected: Vec<String> = Vec::new();
    for (i, r) in plan.rules.iter().enumerate() {
        let mut rr = RuleReport {
            id: r.id.clone(),
            action: r.action,
            symbols: r.symbols.clone(),
            files: r.source.iter().chain(r.oracle.as_ref().map(|o| &o.source)).cloned().collect(),
            cflags: r.cflags.clone().unwrap_or_default(),
            ldflags: r.ldflags.clone().unwrap_or_default(),
            oracle: Vec::new(),
            binaries: Vec::new(),
            sites: 0,
            sites_not_redirected: 0,
        };
        let (results, tested_code) = judge_oracles(i, r, &res, &cases, &cases_sha).map_err(|m| fail(CODE_ORACLE, m))?;
        rr.oracle = results;
        // Sites in the returned binaries.
        for (file, fs) in &binaries {
            let syms: Vec<_> = fs.symbols.iter().filter(|s| r.symbols.contains(&s.symbol)).cloned().collect();
            let uses = |s: &extlink_sites::SymbolSites| s.redirected + s.original > 0 || s.imported || s.defined;
            if !syms.iter().any(uses) {
                continue;
            }
            for s in syms.iter().filter(|_| r.action == Action::Replace) {
                // The replacement in the binary must be the code the oracle ran.
                if let (Some(bin), Some(tested)) = (fs.wrapper_code.get(&s.symbol), tested_code.get(&s.symbol)) {
                    if bin != tested {
                        return Err(fail(CODE_ORACLE, format!("rule {}: {}: __wrap_{} is not the code the oracle tested", r.id, file, s.symbol)));
                    }
                }
                rr.sites += s.redirected;
                let n = s.original + usize::from(s.original == 0 && s.imported && fs.stripped);
                rr.sites_not_redirected += n;
                if s.original > 0 || s.imported {
                    let why = if s.defined { "the binary defines it itself (calls inside that object file are not redirected)" } else { "the call was linked without the rule's --wrap (does the build use LDFLAGS?)" };
                    let list: Vec<String> = s.original_sites.iter().map(site_text).collect();
                    not_redirected.push(format!("rule {}: {}: {} call(s) of {} still reach the original: {}; {}", r.id, file, s.original, s.symbol, why, if list.is_empty() { "sites unknown (stripped)".to_string() } else { list.join(", ") }));
                }
            }
            if r.action == Action::Detect {
                for s in &syms {
                    rr.sites += s.original;
                    if s.original > 0 || s.imported {
                        let list: Vec<String> = s.original_sites.iter().map(site_text).collect();
                        report.warnings.push(format!("rule {} (detect): {}: {} call(s) of {} ({}): {}", r.id, file, s.original, s.symbol, r.reason.as_deref().unwrap_or(""), if list.is_empty() { "sites unknown (stripped)".to_string() } else { list.join(", ") }));
                    }
                }
            }
            let libraries: Vec<LibraryUse> = libs.iter().filter(|(p, l)| p == file && r.symbols.contains(&l.symbol)).map(|(_, l)| l.clone()).collect();
            if r.action == Action::Replace {
                for l in &libraries {
                    report.warnings.push(format!("rule {}: {}: the shared library {} calls {} itself; those calls are not redirected (guest claim)", r.id, file, l.library, l.symbol));
                }
            }
            rr.binaries.push(BinarySites { file: file.clone(), stripped: fs.stripped, symbols: syms, libraries });
        }
        if r.action == Action::Replace && rr.sites == 0 {
            report.warnings.push(format!("rule {}: no call in the returned binaries reaches the replacement", r.id));
        }
        report.rules.push(rr);
    }
    if !not_redirected.is_empty() {
        if plan.policy.on_unredirected == OnUnredirected::Error {
            return Err(fail(CODE_NOT_REDIRECTED, format!("calls not redirected (set [swarog_ext] on_unredirected = \"warn\" to accept):\n{}", not_redirected.join("\n"))));
        }
        report.warnings.extend(not_redirected);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    const C: &[&str] = &["c", "c++"];
    use super::*;

    fn rules() -> Vec<LinkRule> {
        builtin()
    }

    #[test]
    fn test_builtin_rules() {
        let r = rules();
        let ct = r.iter().find(|r| r.id == "ct-memcmp").unwrap();
        assert_eq!(ct.action, Action::Replace);
        assert_eq!(ct.ldflags.as_deref().unwrap(), ["-Wl,--wrap=memcmp", "-Wl,--wrap=bcmp", "-Wl,--wrap=__memcmpeq"]);
        assert!(ct.oracle.is_some());
        let d = r.iter().find(|r| r.id == "audit-unbounded-copy").unwrap();
        assert!(d.oracle.is_none() && d.source.is_none() && d.ldflags.is_none());
    }

    /// Every file of plugins/swarog/rules/link is compiled in.
    #[test]
    fn test_every_rule_file_is_compiled_in() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/swarog/rules/link");
        let mut on_disk = Vec::new();
        for sub in ["", "src", "oracle"] {
            for e in std::fs::read_dir(dir.join(sub)).unwrap().flatten() {
                if e.path().is_file() {
                    let n = e.file_name().to_string_lossy().to_string();
                    on_disk.push(if sub.is_empty() { n } else { format!("{}/{}", sub, n) });
                }
            }
        }
        on_disk.sort();
        let mut listed: Vec<String> = RULE_FILES.iter().chain(RULE_SOURCES).map(|(n, _)| n.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }

    /// The server applies the rules exactly as `automagicon.py link` compiles them.
    #[test]
    fn test_same_plan_as_automagicon_py() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let files: Vec<String> = RULE_FILES.iter().map(|(n, _)| root.join("plugins/swarog/rules/link").join(n).to_string_lossy().to_string()).collect();
        let out = std::process::Command::new("python3").arg("-I").arg(root.join("plugins/swarog/tools/automagicon/automagicon.py")).arg("link").args(&files).output().expect("python3");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let py: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let rs = serde_json::json!({ "format": "automagicon-link", "version": 0, "rules": rules() });
        assert_eq!(py, rs);
    }

    fn file(rule: &str) -> String {
        format!("{{\"format\": \"automagicon\", \"version\": 0, \"rules\": [{}]}}", rule)
    }
    const WHEN: &str = r#""when": {"targets": ["x86_64-unknown-linux-gnu"], "languages": ["c"], "libc": "glibc"}"#;

    #[test]
    fn test_load_refuses() {
        let srcs = [("src/y.c", "int __wrap_foo(void) {}"), ("oracle/d.c", "")];
        let ok = format!(r#"{{"id": "x", "layer": "link", "match": {{"symbols": ["foo"]}}, {}, "action": "replace",
            "replace": {{"method": "wrap", "source": "src/y.c"}}, "oracle": {{"driver": "cmp3", "source": "oracle/d.c", "checks": [{{"symbol": "foo", "compare": "sign"}}]}}}}"#, WHEN);
        assert!(load(&[("t", &file(&ok))], &srcs).is_ok());
        let bad = |from: &str, to: &str, want: &str| {
            let t = file(&ok.replace(from, to));
            let e = load(&[("t", &t)], &srcs).expect_err(to);
            assert!(e.contains(want), "{}: {}", to, e);
        };
        bad("\"wrap\"", "\"defsym\"", "not implemented");
        bad("src/y.c\"}", "src/y.c\", \"cflags\": [\"-O3\"]}", "replace.cflags");
        bad("\"symbols\": [\"foo\"]", "\"symbols\": [\"foo\", \"bar\"]", "does not define __wrap_bar");
        bad("\"compare\": \"sign\"", "\"compare\": \"close\"", "unknown variant");
        bad("\"action\": \"replace\"", "\"action\": \"detect\"", "has no replace and no oracle");
        bad(", \"oracle\"", ", \"oracl\"", "unknown field");
        bad("src/y.c\"}", "src/z.c\"}", "file src/z.c not found");
        // a detect rule is never given flags or files
        let d = format!(r#"{{"id": "d", "layer": "link", "match": {{"symbols": ["gets"]}}, {}, "action": "detect", "reason": "r"}}"#, WHEN);
        let r = load(&[("t", &file(&d))], &srcs).unwrap();
        assert!(r[0].ldflags.is_none() && r[0].cflags.is_none() && r[0].source.is_none());
        assert!(load(&[("t", &file(&d.replace(", \"reason\": \"r\"", "")))], &srcs).unwrap_err().contains("needs a reason"));
        assert!(load(&[("t", &file(&format!("{}, {}", ok, ok.replace("\"x\"", "\"y\""))))], &srcs).unwrap_err().contains("already replaced"));
    }

    #[test]
    fn test_policy() {
        let r = rules();
        assert_eq!(parse_policy("", &r).unwrap(), None);
        assert_eq!(parse_policy("[swarog_ext]\n", &r).unwrap(), None);
        assert_eq!(parse_policy("[swarog_ext]\nlink = []\n", &r).unwrap(), None);
        let p = parse_policy("[swarog_ext]\nlink = [\"ct-memcmp\", \"audit-unbounded-copy\"]\n", &r).unwrap().unwrap();
        assert_eq!(p.link, ["ct-memcmp", "audit-unbounded-copy"]);
        assert_eq!(p.on_unredirected, OnUnredirected::Error);
        let w = parse_policy("[swarog_ext]\nlink = [\"ct-memcmp\"]\non_unredirected = \"warn\"\n", &r).unwrap().unwrap();
        assert_eq!(w.on_unredirected, OnUnredirected::Warn);
        for (t, want) in [
            ("link = [\"nope\"]", "unknown rule \"nope\" (known: ct-memcmp, audit-unbounded-copy)"),
            ("link = [\"ct-memcmp\", \"ct-memcmp\"]", "listed twice"),
            ("link = [\"ct-memcmp\"]\non_unredirected = \"ignore\"", "on_unredirected: expected"),
            ("on_unredirected = \"warn\"", "needs link rules"),
            ("link = \"ct-memcmp\"", "invalid type"),
            ("ir = [\"x\"]", "unknown field"),
        ] {
            let e = parse_policy(&format!("[swarog_ext]\n{}\n", t), &r).unwrap_err();
            assert!(e.starts_with("KV-B0009") && e.contains(want), "{}: {}", t, e);
        }
    }

    #[test]
    fn test_plan_conditions() {
        let r = rules();
        let p = parse_policy("[swarog_ext]\nlink = [\"ct-memcmp\", \"audit-unbounded-copy\"]\n", &r).unwrap().unwrap();
        assert!(plan(p.clone(), &r, C, None, true).is_ok());
        assert!(plan(p.clone(), &r, C, Some("x86_64-unknown-linux-gnu"), true).is_ok());
        assert!(plan(p.clone(), &r, &[], None, true).unwrap_err().contains("C/C++ builds only"));
        assert!(plan(p.clone(), &r, C, Some("i686-unknown-linux-gnu"), true).unwrap_err().contains("does not apply to the target"));
        assert!(plan(p, &r, C, None, false).unwrap_err().contains("Firecracker"));
    }

    #[test]
    fn test_flags_and_guest_files() {
        let r = rules();
        let p = parse_policy("[swarog_ext]\nlink = [\"audit-unbounded-copy\", \"ct-memcmp\"]\n", &r).unwrap().unwrap();
        let pl = plan(p, &r, C, None, true).unwrap();
        let (c, l) = pl.build_flags();
        assert_eq!(c, ["-fno-builtin-memcmp", "-fno-builtin-bcmp"]);
        assert_eq!(l, ["-Wl,--wrap=memcmp", "-Wl,--wrap=bcmp", "-Wl,--wrap=__memcmpeq", "/run/in/koval-ext/xl-1.o"]);
        let f: BTreeMap<String, Vec<u8>> = pl.ctl_files().into_iter().collect();
        assert_eq!(f["xl-rules"], b"1\0");
        assert_eq!(f["xl-checks"], b"1\0memcmp\0cmp3\0sign\x001\0bcmp\0cmp3\0zero\x001\0__memcmpeq\0cmp3\0zero\0");
        assert!(String::from_utf8_lossy(&f["xl-1.c"]).contains("__wrap_memcmp"));
        assert!(f.contains_key("xl-1-oracle.c") && f.contains_key("xl-cases-cmp3.bin") && f.contains_key("xl-cases-cmp3.expect"));
        assert!(!f.contains_key("xl-0.c"), "a detect rule has no replacement");
        assert!(String::from_utf8_lossy(&f["xl-symbols"]).contains("strcpy\0"));
        // Only detect rules: no flags at all.
        let d = plan(parse_policy("[swarog_ext]\nlink = [\"audit-unbounded-copy\"]\n", &r).unwrap().unwrap(), &r, C, None, true).unwrap();
        assert_eq!(d.build_flags(), (vec![], vec![]));
        assert_eq!(d.ctl_files().iter().find(|(n, _)| n == "xl-rules").unwrap().1, b"");
        // The cache text names the rules and changes with the policy.
        assert_ne!(pl.cache_string(), d.cache_string());
        assert!(pl.cache_string().contains(&r[0].source.as_ref().unwrap().sha256));
    }

    #[test]
    fn test_cases_and_reference() {
        let c = cmp3_cases();
        assert!(c.len() > 3000, "{}", c.len());
        assert_eq!(c, cmp3_cases(), "deterministic");
        assert!(c.iter().all(|x| x.a.len() == x.b.len() && x.off_a < 16 && x.off_b < 16));
        let bytes = cmp3_encode(&c);
        assert_eq!(&bytes[..4], b"KXC1");
        assert!(bytes.len() < 4 << 20);
        let case = |a: &[u8], b: &[u8]| Case { a: a.to_vec(), b: b.to_vec(), off_a: 0, off_b: 0 };
        assert_eq!(cmp3_reference(&case(b"\x80", b"\x7f")), 1, "unsigned bytes");
        assert_eq!(cmp3_reference(&case(b"\x00\xff", b"\x01\x00")), -1, "the first difference counts");
        assert_eq!(cmp3_reference(&case(b"", b"")), 0);
        // Both signs, equal buffers, high bytes and all lengths are covered.
        assert!(c.iter().any(|x| cmp3_reference(x) > 0) && c.iter().any(|x| cmp3_reference(x) < 0) && c.iter().any(|x| cmp3_reference(x) == 0));
        assert!(c.iter().any(|x| x.a.len() == 65536));
    }

    fn results(c: &[Case], f: impl Fn(&Case) -> (i32, i32)) -> String {
        c.iter().map(|x| { let (a, b) = f(x); format!("{} {}\n", a, b) }).collect()
    }

    #[test]
    fn test_judge() {
        let c = cmp3_cases();
        let good = results(&c, |x| (cmp3_reference(x), cmp3_reference(x).signum() * 3));
        assert_eq!(judge_cmp3(&c, Compare::Sign, &good).0, "pass");
        assert_eq!(judge_cmp3(&c, Compare::Zero, &good).0, "pass");
        assert_eq!(judge_cmp3(&c, Compare::Exact, &good).0, "mismatch", "values differ");
        // A replacement that compares signed bytes: caught.
        let signed = results(&c, |x| {
            let y = x.a.iter().zip(&x.b).find(|(p, q)| p != q).map_or(0, |(p, q)| *p as i8 as i32 - *q as i8 as i32);
            (cmp3_reference(x), y)
        });
        let (v, d) = judge_cmp3(&c, Compare::Sign, &signed);
        assert_eq!(v, "mismatch");
        assert!(d.unwrap().contains("reference"));
        // One that looks only at the last difference: caught.
        let last = results(&c, |x| (cmp3_reference(x), x.a.iter().zip(&x.b).rev().find(|(p, q)| p != q).map_or(0, |(p, q)| *p as i32 - *q as i32)));
        assert_eq!(judge_cmp3(&c, Compare::Sign, &last).0, "mismatch");
        // Always "equal": caught even under zero.
        assert_eq!(judge_cmp3(&c, Compare::Zero, &results(&c, |x| (cmp3_reference(x), 0))).0, "mismatch");
        // A wrong library, missing or malformed lines: no verdict.
        assert_eq!(judge_cmp3(&c, Compare::Sign, &results(&c, |_| (0, 0))).0, "no_verdict");
        assert_eq!(judge_cmp3(&c, Compare::Sign, "0 0\n").0, "no_verdict");
        let mut bad = good.clone();
        bad.insert(0, 'x');
        assert_eq!(judge_cmp3(&c, Compare::Sign, &bad).0, "no_verdict");
    }

    /// The guest script and the host's judgement without a VM, with the cc
    /// of this machine (skipped without one): prepare (replacement and
    /// oracles), a build of the make-extlink fixture with the plan's flags,
    /// libs, then `report_from_outputs`. Also a wrong replacement and a build
    /// without --wrap.
    #[test]
    fn test_guest_script_and_report_on_this_machine() {
        let ok = std::process::Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("skipped: no cc");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/make-extlink");
        // `swap`: a source compiled over the tested object after the oracle ran.
        let run = |name: &str, rule_set: &[LinkRule], toml: &str, wrap: bool, swap: Option<&str>| -> Result<Report, String> {
            let root = std::env::temp_dir().join(format!("koval_xl_host_{}_{}", name, uuid::Uuid::new_v4()));
            let (ctl, out, obj) = (root.join("ctl"), root.join("out"), root.join("obj"));
            for d in [&ctl, &out, &obj] {
                std::fs::create_dir_all(d).unwrap();
            }
            let pl = plan(parse_policy(toml, rule_set).unwrap().unwrap(), rule_set, C, None, true).unwrap();
            for (n, data) in pl.ctl_files() {
                std::fs::write(ctl.join(n), data).unwrap();
            }
            std::fs::write(ctl.join("env"), b"CC=cc\0").unwrap();
            let script = include_str!("../../sandbox/guest-ext-link.sh")
                .replace("/run/ctl/", &format!("{}/", ctl.display()))
                .replace("OBJ=/run/in/koval-ext", &format!("OBJ={}", obj.display()))
                .replace("/etc/profile.d/", "/nonexistent/");
            std::fs::write(root.join("x.sh"), script).unwrap();
            let phase = |p: &str| {
                let o = std::process::Command::new("bash").arg(root.join("x.sh")).arg(p).env("OUT", &out).output().unwrap();
                eprintln!("[{}] {}: {}", name, p, String::from_utf8_lossy(&o.stdout));
                o.status.code()
            };
            // As the guest command does: a failed prepare ends the job, and
            // the build below never starts.
            let st = phase("prepare");
            if st == Some(ORACLE_EXIT) {
                let e = stopped_before_build(&pl, &out).expect("a failing oracle");
                std::fs::remove_dir_all(&root).ok();
                return Err(e);
            }
            assert_eq!(st, Some(0), "{}", name);
            if let Some(s) = swap {
                std::fs::write(root.join("swap.c"), s).unwrap();
                let st = std::process::Command::new("cc").args(["-O2", "-fPIC", "-fno-builtin", "-c"]).arg(root.join("swap.c")).arg("-o").arg(obj.join("xl-0.o")).status().unwrap();
                assert!(st.success());
            }
            let (c, l) = pl.build_flags();
            let l: Vec<String> = l.into_iter().filter(|f| wrap || !f.starts_with("-Wl,--wrap")).map(|f| f.replace(GUEST_OBJ_DIR, &obj.to_string_lossy())).collect();
            let st = std::process::Command::new("cc")
                .args(&c)
                .args(&l)
                .arg("-o")
                .arg(out.join("xlcheck"))
                .arg(fixture.join("main.c"))
                .arg(fixture.join("legacy.c"))
                .status()
                .unwrap();
            assert!(st.success());
            assert_eq!(phase("libs"), Some(0));
            let r = report_from_outputs(&pl, &out);
            std::fs::remove_dir_all(&root).ok();
            r
        };
        let toml = std::fs::read_to_string(fixture.join("koval.toml")).unwrap();
        let r = run("good", &rules(), &toml, true, None).unwrap();
        // A build that happens to end with the oracle's status, after passing
        // oracles, is not an oracle failure.
        {
            let d = std::env::temp_dir().join(format!("koval_xl_exit6_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(d.join(RESULTS_DIR)).unwrap();
            let pl = plan(parse_policy(&toml, &rules()).unwrap().unwrap(), &rules(), C, None, true).unwrap();
            let cases = cmp3_cases();
            let good: String = cases.iter().map(|c| format!("{} {}\n", cmp3_reference(c), cmp3_reference(c))).collect();
            std::fs::write(d.join("x.c"), "#include <string.h>\nint __wrap_memcmp(const void*,const void*,size_t);int __wrap_bcmp(const void*,const void*,size_t);int __wrap___memcmpeq(const void*,const void*,size_t);\n").unwrap();
            for c in ["memcmp", "bcmp", "__memcmpeq"] {
                let src = format!("#include <stddef.h>\nint {c}(const void*,const void*,size_t);int __wrap_{c}(const void*a,const void*b,size_t n){{return 0;}}\nvolatile size_t n=1;int main(void){{return {c}(\"a\",\"b\",n)+__wrap_{c}(\"a\",\"b\",n);}}\n");
                std::fs::write(d.join("drv.c"), src).unwrap();
                let st = std::process::Command::new("cc").args(["-fno-builtin", "-o"]).arg(d.join(RESULTS_DIR).join(format!("driver-0-{c}"))).arg(d.join("drv.c")).status().unwrap();
                assert!(st.success());
                std::fs::write(d.join(RESULTS_DIR).join(format!("oracle-0-{c}.status")), "0\n").unwrap();
                std::fs::write(d.join(RESULTS_DIR).join(format!("oracle-0-{c}.txt")), &good).unwrap();
            }
            assert_eq!(stopped_before_build(&pl, &d), None);
            std::fs::write(d.join(RESULTS_DIR).join("oracle-0-bcmp.status"), "134\n").unwrap();
            assert!(stopped_before_build(&pl, &d).unwrap().contains("oracle of bcmp"));
            std::fs::remove_dir_all(&d).ok();
        }
        assert!(replacement_failed(Some(5), "swarog-ext: the replacement of rule 0 does not compile with gcc\n").unwrap().starts_with(CODE_ORACLE));
        assert_eq!(replacement_failed(Some(2), "swarog-ext: the replacement of rule 0 does not compile with gcc\n"), None);
        assert_eq!(replacement_failed(Some(5), "configure: error\n"), None);
        let ct = &r.rules[0];
        assert_eq!(ct.oracle.len(), 3);
        assert!(ct.oracle.iter().all(|o| o.verdict == "pass"), "{:?}", ct.oracle);
        let m = ct.binaries[0].symbols.iter().find(|s| s.symbol == "memcmp").unwrap();
        assert!(m.redirected >= 2 && m.original == 0 && !m.imported, "{:?}", m);
        let b = ct.binaries[0].symbols.iter().find(|s| s.symbol == "bcmp").unwrap();
        assert!(b.defined && b.original_sites.iter().any(|s| s.function.as_deref() == Some("legacy_equal")), "{:?}", b);
        assert!(r.warnings.iter().any(|w| w.contains("legacy_equal")), "{:?}", r.warnings);
        // on_unredirected = "error": the bcmp of legacy.c fails the job.
        let e = run("strict", &rules(), &toml.replace("on_unredirected = \"warn\"\n", ""), true, None).unwrap_err();
        assert!(e.starts_with(CODE_NOT_REDIRECTED) && e.contains("legacy_equal"), "{}", e);
        // Without --wrap (a build that drops the flag): memcmp calls reach the library.
        let e = run("nowrap", &rules(), &toml.replace("on_unredirected = \"warn\"\n", ""), false, None).unwrap_err();
        assert!(e.starts_with(CODE_NOT_REDIRECTED) && e.contains("of memcmp still reach the original"), "{}", e);
        // A wrong replacement (signed bytes) fails its oracle.
        let ct_src = RULE_SOURCES[0].1.replace("(uint32_t)x[i] - (uint32_t)y[i]", "(uint32_t)(signed char)x[i] - (uint32_t)(signed char)y[i]");
        assert_ne!(ct_src, RULE_SOURCES[0].1);
        let broken = load(RULE_FILES, &[("src/ct_memcmp.c", &ct_src), RULE_SOURCES[1]]).unwrap();
        let e = run("broken", &broken, &toml, true, None).unwrap_err();
        assert!(e.starts_with(CODE_ORACLE) && e.contains("stopped before the build"), "{}", e);
        assert!(e.contains("oracle of memcmp") && e.contains("found a difference") && e.contains("first difference at Some("), "{}", e);
        // A replacement that ends the driver early (status 0, too few
        // results), one that crashes it, and a driver that does not compile.
        for (name, src, oracle, want) in [
            ("short", "if (n > 100) exit(0);", "", "results for"),
            ("crash", "if (n > 100) abort();", "", "did not run to the end"),
            ("nodriver", "", "#error no driver\n", "did not run to the end (status \"compile-error\")"),
        ] {
            let c = format!("#include <stdlib.h>\n{}", RULE_SOURCES[0].1.replace("    uint32_t r = 0, done = 0;", &format!("    {}\n    uint32_t r = 0, done = 0;", src)));
            let o = format!("{}{}", oracle, RULE_SOURCES[1].1);
            let rules = load(RULE_FILES, &[("src/ct_memcmp.c", &c), ("oracle/cmp3.c", &o)]).unwrap();
            let e = run(name, &rules, &toml, true, None).unwrap_err();
            assert!(e.starts_with(CODE_ORACLE) && e.contains("stopped before the build") && e.contains(want), "{}: {}", name, e);
        }
        // The build linked other code than the oracle tested.
        let e = run("swapped", &rules(), &toml, true, Some(&ct_src)).unwrap_err();
        assert!(e.starts_with(CODE_ORACLE) && e.contains("is not the code the oracle tested"), "{}", e);
    }

    /// A returned directory as the build VM leaves it, made with this
    /// machine's cc: `w.o` with the replacements, passing oracles with their
    /// drivers, no library uses. `None` without a compiler.
    fn returned(name: &str) -> Option<std::path::PathBuf> {
        let d = std::env::temp_dir().join(format!("koval_xl_{}_{}", name, uuid::Uuid::new_v4()));
        let res = d.join(RESULTS_DIR);
        std::fs::create_dir_all(&res).unwrap();
        let wrap = |c: &str| format!("int __wrap_{c}(const void *a, const void *b, unsigned long n) {{ return n == 99 ? *(const char *)a : 0; }}\n");
        cc(&d, &[("w.c", &["memcmp", "bcmp", "__memcmpeq"].map(wrap).concat())], &["-c", "-o", ".koval-w.o"])?;
        let good: String = cmp3_cases().iter().map(|c| format!("{} {}\n", cmp3_reference(c), cmp3_reference(c))).collect();
        for c in ["memcmp", "bcmp", "__memcmpeq"] {
            let src = format!("int {c}(const void *, const void *, unsigned long), __wrap_{c}(const void *, const void *, unsigned long);\nvolatile unsigned long n = 1;\nint main(void) {{ return {c}(\"a\", \"b\", n) + __wrap_{c}(\"a\", \"b\", n); }}\n");
            cc(&d, &[("drv.c", &src)], &[".koval-w.o", "-o", &format!("{RESULTS_DIR}/driver-0-{c}")])?;
            std::fs::write(res.join(format!("oracle-0-{c}.status")), "0\n").unwrap();
            std::fs::write(res.join(format!("oracle-0-{c}.txt")), &good).unwrap();
        }
        std::fs::write(res.join("libs"), "").unwrap();
        Some(d)
    }

    /// Compiles `files` in `d` and removes them again.
    fn cc(d: &Path, files: &[(&str, &str)], args: &[&str]) -> Option<()> {
        for (n, text) in files {
            std::fs::write(d.join(n), text).unwrap();
        }
        let st = std::process::Command::new("cc").current_dir(d).args(["-O1", "-fno-builtin"]).args(files.iter().map(|f| f.0)).args(args).status().ok()?;
        files.iter().for_each(|(n, _)| std::fs::remove_file(d.join(n)).unwrap());
        assert!(st.success());
        Some(())
    }

    const CALLS: &str = "int memcmp(const void *, const void *, unsigned long);\nint main(int c, char **v) { return memcmp(v[0], v[0] + c, 3); }\n";

    /// The record of `ct-memcmp` for the directory, as JSON.
    fn record(d: &Path, on_unredirected: &str) -> Result<serde_json::Value, String> {
        let toml = format!("[swarog_ext]\nlink = [\"ct-memcmp\"]\non_unredirected = \"{on_unredirected}\"\n");
        let pl = plan(parse_policy(&toml, &rules()).unwrap().unwrap(), &rules(), C, None, true).unwrap();
        report_from_outputs(&pl, d).map(|r| serde_json::to_value(r).unwrap())
    }

    fn memcmp_of<'a>(r: &'a serde_json::Value, file: &str) -> &'a serde_json::Value {
        let b = r["rules"][0]["binaries"].as_array().unwrap().iter().find(|b| b["file"] == file).unwrap_or_else(|| panic!("{file} is not in {r}"));
        b["symbols"].as_array().unwrap().iter().find(|s| s["symbol"] == "memcmp").unwrap()
    }

    /// The record says what was compared with what, and what was not.
    #[test]
    fn the_record_says_what_was_compared() {
        let Some(d) = returned("said") else { return };
        cc(&d, &[("m.c", CALLS)], &[".koval-w.o", "-Wl,--wrap=memcmp", "-o", "prog"]).unwrap();
        cc(&d, &[("m.c", CALLS)], &[".koval-w.o", "-Wl,--wrap=memcmp", "-s", "-o", "stripped"]).unwrap();
        let r = record(&d, "error").unwrap();
        assert_eq!(memcmp_of(&r, "prog")["replacement_code"], "same_as_driver", "{r}");
        assert_eq!(memcmp_of(&r, "stripped")["replacement_code"], "no_symbol_table", "{r}");
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("stripped") && w.as_str().unwrap().contains("not checked")), "{r}");
        // The driver and its output come from the VM that ran the build.
        assert_eq!(r["basis"], serde_json::json!({ "oracle": "build_vm", "libraries": "build_vm", "replacement_code": "driver_from_build_vm", "call_sites": "server" }));
        std::fs::remove_dir_all(&d).ok();
    }

    /// Two functions of the replacement's name, one of them other code.
    #[test]
    fn every_function_of_the_replacements_name_is_compared() {
        let Some(d) = returned("twice") else { return };
        let other = "static __attribute__((noinline)) int __wrap_memcmp(const char *a) { return a[1] + 77; }\nint other(const char *a) { return __wrap_memcmp(a); }\n";
        for order in [["m.c", "other.c"], ["other.c", "m.c"]] {
            let files: Vec<(&str, &str)> = order.iter().map(|n| (*n, if *n == "m.c" { CALLS } else { other })).collect();
            cc(&d, &files, &[".koval-w.o", "-Wl,--wrap=memcmp", "-o", "prog"]).unwrap();
            let e = record(&d, "warn").unwrap_err();
            assert!(e.starts_with(CODE_ORACLE) && e.contains("__wrap_memcmp is not the code"), "{e}");
        }
        std::fs::remove_dir_all(&d).ok();
    }

    /// A program whose sections do not describe it: the list of its calls
    /// would not be complete.
    #[test]
    fn a_program_that_cannot_be_read_in_full_is_not_passed_over() {
        let Some(d) = returned("odd") else { return };
        cc(&d, &[("m.c", CALLS)], &["-o", "prog"]).unwrap();
        let mut b = std::fs::read(d.join("prog")).unwrap();
        b[0x28..0x30].fill(0); // e_shoff
        b[0x3a..0x40].fill(0); // e_shentsize, e_shnum, e_shstrndx
        std::fs::write(d.join("prog"), &b).unwrap();
        let e = record(&d, "error").unwrap_err();
        assert!(e.starts_with(CODE_NOT_REDIRECTED) && e.contains("prog"), "{e}");
        let r = record(&d, "warn").unwrap();
        assert!(r["warnings"].to_string().contains("prog"), "{r}");
        std::fs::remove_dir_all(&d).ok();
    }

    /// Files without linked code have no call sites to list: they are named.
    #[test]
    fn libraries_and_objects_are_named_as_not_examined() {
        let Some(d) = returned("named") else { return };
        cc(&d, &[("m.c", CALLS)], &[".koval-w.o", "-Wl,--wrap=memcmp", "-o", "prog"]).unwrap();
        cc(&d, &[("m.c", CALLS)], &["-c", "-o", "part.o"]).unwrap();
        std::fs::create_dir_all(d.join("lib")).unwrap();
        assert!(std::process::Command::new("ar").current_dir(&d).args(["crs", "lib/liba.a", "part.o"]).status().unwrap().success());
        let r = record(&d, "error").unwrap();
        let named: Vec<&str> = r["not_examined"].as_array().unwrap_or_else(|| panic!("{r}")).iter().map(|f| f["file"].as_str().unwrap()).collect();
        assert_eq!(named, ["lib/liba.a", "part.o"], "{r}");
        std::fs::remove_dir_all(&d).ok();
    }

    /// The guest's comparison (awk) and the server's `judge_cmp3` agree on
    /// which outputs pass.
    #[test]
    fn test_guest_comparison_matches_the_servers() {
        let script = include_str!("../../sandbox/guest-ext-link.sh");
        let function = &script[script.find("agrees() {").unwrap()..script.find("\ncase \"${1:-}\" in").unwrap()];
        let cases: Vec<Case> = cmp3_cases().into_iter().take(60).collect();
        let dir = std::env::temp_dir().join(format!("koval_xl_awk_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let expect: String = cases.iter().map(|c| format!("{}\n", cmp3_reference(c))).collect();
        std::fs::write(dir.join("expect"), expect).unwrap();
        let outputs = |f: &dyn Fn(i32) -> (i32, i32)| -> String { cases.iter().map(|c| { let (x, y) = f(cmp3_reference(c)); format!("{} {}\n", x, y) }).collect() };
        let good = outputs(&|r| (r, r));
        let texts = [
            good.clone(),
            outputs(&|r| (r, r.signum())),
            outputs(&|r| (r.signum(), r)),
            outputs(&|r| (r, -r)),
            outputs(&|r| (r, i32::from(r != 0))),
            outputs(&|r| (r, 0)),
            outputs(&|r| (0, r)),
            good.lines().take(59).map(|l| format!("{}\n", l)).collect(),
            format!("{}0 0\n", good),
            good.replacen("0 0", "0 0 0", 1),
            good.replacen("0 0", "0 x", 1),
            String::new(),
        ];
        for (mode, cmp) in [("exact", Compare::Exact), ("sign", Compare::Sign), ("zero", Compare::Zero)] {
            for (n, text) in texts.iter().enumerate() {
                std::fs::write(dir.join("out"), text).unwrap();
                let st = std::process::Command::new("bash")
                    .args(["-c", &format!("{}\nagrees \"$1\" \"$2\" \"$3\"", function), "x", mode])
                    .args([dir.join("expect"), dir.join("out")])
                    .status()
                    .unwrap();
                assert_eq!(st.success(), judge_cmp3(&cases, cmp, text).0 == "pass", "{} output {}", mode, n);
            }
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn test_libs_parse() {
        let syms = vec!["memcmp".to_string()];
        let l = parse_libs("prog\tlibstdc++.so.6\tmemcmp\n", &syms).unwrap();
        assert_eq!(l[0].1.library, "libstdc++.so.6");
        for t in ["prog\tlib\tstrcpy\n", "prog\t/lib/x\tmemcmp\n", "a\tb\n", "prog\tlib\tmemcmp\textra\n"] {
            assert!(parse_libs(t, &syms).is_err(), "{:?}", t);
        }
    }
}
