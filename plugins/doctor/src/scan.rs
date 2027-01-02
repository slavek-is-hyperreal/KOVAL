//! The scan of a finished file as KOVAL's server makes it after a build: which
//! instructions the target lacks ([`file`]) and which of them run only after a
//! CPUID test of what they need ([`prove`]). The server's child process
//! (`core/server/src/isaguard.rs`) and the scanner plugin run this same code, so
//! both find the same.

use crate::{code, elf, isa, MAX_FILE_BYTES};
use schema::scan::{clean, Origin, Proof, ScanResult, Site, Violation, LIST_MAX};
use std::collections::BTreeSet;
use std::path::Path;

/// Undecodable places inside known functions of one file that are kept for the
/// jump-table rule of `code::reached_unknown` (the walk needs none of them).
/// In doubt, the ones past the limit count as reached.
pub const UNDECODABLE_MAX: usize = 1 << 20;
/// Addresses of reached undecodable bytes named per file.
const UNKNOWN_AT: usize = 3;
/// Crates of the precompiled standard library that have instructions above the
/// baseline (`plugins/swarog/docs/koval-integration.md` 8.5). Generic and inline code of
/// `core` and `std` is compiled with the project, so the SWARog build reaches it.
const PRECOMPILED: &[&str] = &["compiler_builtins", "std_detect"];

/// The [`Origin`] of a function's symbol.
pub fn origin(function: Option<&str>) -> Origin {
    let Some(f) = function else { return Origin::NoName };
    // LTO renames local symbols to `name.llvm.<number>`.
    let f = f.split_once(".llvm.").map_or(f, |(name, _)| name);
    // Rust symbols: v0, or legacy with its hash (C++ also starts with `_ZN`).
    if !(f.starts_with("_R") || (f.starts_with("_ZN") && f.ends_with('E') && f.contains("17h"))) {
        // Assembly, C, C++ or `#[no_mangle]`.
        return Origin::Other;
    }
    if PRECOMPILED.iter().any(|c| f.contains(&format!("{}{c}", c.len()))) {
        Origin::Precompiled
    } else {
        Origin::Rust
    }
}

/// An ELF header that names an x86 machine, whatever else it says.
pub fn is_x86_elf(b: &[u8]) -> bool {
    let machine = |le: bool| {
        b.get(18..20).map(|m| {
            let m = [m[0], m[1]];
            if le { u16::from_le_bytes(m) } else { u16::from_be_bytes(m) }
        })
    };
    b.len() >= 20 && &b[..4] == b"\x7fELF" && matches!(machine(b[5] == 1), Some(62 | 3))
}

/// Counts the instructions of one ELF file that the target lacks into `r`.
/// `Ok(false)` when it is not x86 ELF. The executable bytes, the functions
/// and the decoding are `code`'s, as in the report of `swarog doctor`, so
/// both count the same instructions. A file that cannot be read in full is an
/// error: what was not decoded must not pass as clean.
fn scan_bytes(bytes: &[u8], profile_flags: &[String], member: Option<&str>, undecodable_max: usize, r: &mut ScanResult) -> Result<bool, String> {
    use iced_x86::Mnemonic;
    let Some(e) = elf::Elf::parse(bytes) else {
        return if is_x86_elf(bytes) {
            Err("a malformed x86 ELF file cannot be scanned".to_string())
        } else {
            Ok(false)
        };
    };
    let view = code::view(&e, bytes);
    if !view.problems.is_empty() {
        return Err(format!("the file cannot be scanned in full: {}", view.problems.join("; ")));
    }
    let functions = code::functions(&e, bytes, &view.ranges);
    let starts: Vec<u64> = functions.iter().map(|f| f.start).collect();
    // Names as the file spells them.
    let mut names: Vec<(u64, &str)> = e
        .symtab
        .iter()
        .filter(|s| s.typ == elf::STT_FUNC && s.value != 0 && e.etype != elf::ET_REL)
        .map(|s| (s.value, s.name.as_str()))
        .collect();
    names.sort_unstable();
    let has = |names: &[&str]| names.iter().any(|n| profile_flags.iter().any(|f| f == n));
    let has_bmi1 = has(&["bmi1"]);
    let mut fmt = iced_x86::FastFormatter::new();
    let mut text = String::new();
    let mut stray = None;
    let mut invalid = Vec::new();
    let mut invalid_dropped = 0usize;
    code::sweep(e.bitness, bytes, &view.ranges, &starts, |ins, aligned| {
        let known = || {
            let i = functions.partition_point(|f| f.start <= ins.ip());
            i > 0 && ins.ip() < functions[i - 1].end
        };
        if aligned && known() {
            stray = stray.or_else(|| view.stray(ins));
        }
        if ins.is_invalid() {
            r.undecodable += 1;
            // Outside every known function only the walk can reach it.
            if known() {
                if invalid.len() < undecodable_max {
                    invalid.push(ins.ip());
                } else {
                    invalid_dropped += 1;
                }
            }
            return;
        }
        r.instructions += 1;
        let lacks = isa::missing(ins, profile_flags);
        let missing: Vec<String> = lacks.iter().map(|m| m.name.clone()).collect();
        if missing.is_empty() {
            return;
        }
        if ins.mnemonic() == Mnemonic::Tzcnt && !has_bmi1 && missing == ["bmi1"] {
            r.tzcnt_on_non_bmi += 1;
            return;
        }
        if isa::is_prefetchw_hint(ins, &lacks, profile_flags) {
            r.prefetchw_as_hint += 1;
            return;
        }
        r.outside += 1;
        text.clear();
        fmt.format(ins, &mut text);
        let mn = text.split_whitespace().next().unwrap_or("?").to_string();
        *r.by_mnemonic.entry(mn).or_insert(0) += 1;
        let mut key = missing.clone();
        key.sort();
        key.dedup();
        *r.by_needs.entry(key.join("+")).or_insert(0) += 1;
        if r.violations.len() < LIST_MAX {
            let ip = ins.ip();
            // In a relocatable object every section starts at 0, so an
            // address names no function: the member is named instead.
            let function = member.map(str::to_string).or_else(|| {
                let idx = names.partition_point(|(a, _)| *a <= ip);
                (idx > 0).then(|| names[idx - 1].1.to_string())
            });
            let origin = origin(function.as_deref());
            r.violations.push(Violation { address: format!("{:#x}", ip), instruction: text.clone(), needs: missing, function, guard: None, reason: None, origin, count: 1 });
        }
    });
    if let Some(t) = stray {
        return Err(format!("the file cannot be scanned in full: code branches to {t:#x}, in an area not marked executable"));
    }
    if !view.relocatable {
        let reached = code::reached_unknown(&e, bytes, &view.ranges, &functions, &invalid);
        r.walk_cut |= reached.cut;
        let reached = reached.at;
        r.undecodable_reached += (reached.len() + invalid_dropped) as u64;
        // The sweep does not count what a branch into an instruction reaches.
        r.undecodable = r.undecodable.max(r.undecodable_reached);
        let room = UNKNOWN_AT.saturating_sub(r.undecodable_reached_at.len());
        r.undecodable_reached_at.extend(reached.iter().take(room).map(|a| format!("{a:#x}")));
    }
    Ok(true)
}

/// The name of an archive member from its header field `raw`; `long` is the
/// name table. A BSD long name stands before the contents and is cut off them.
fn member_name(raw: &str, long: &[u8], data: &mut &[u8]) -> String {
    let name = if let Some(n) = raw.strip_prefix("#1/").and_then(|n| n.parse::<usize>().ok()).filter(|n| *n <= data.len()) {
        let (name, rest) = data.split_at(n);
        *data = rest;
        String::from_utf8_lossy(name).trim_end_matches('\0').to_string()
    } else if let Some(rest) = raw.strip_prefix('/').and_then(|o| long.get(o.parse::<usize>().ok()?..)) {
        let len = rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
        String::from_utf8_lossy(&rest[..len]).to_string()
    } else {
        raw.to_string()
    };
    name.trim_end_matches('/').chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Scans one file against the target's probe flags; errors call it `show`.
/// `Ok(None)` when it is neither an x86 ELF file nor a static library holding
/// one (scripts, data). `undecodable_max`: [`UNDECODABLE_MAX`].
pub fn file(path: &Path, show: &str, profile_flags: &[String], undecodable_max: usize) -> Result<Option<ScanResult>, String> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {}", show, e))?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_FILE_BYTES {
        let mut head = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(64).read_to_end(&mut head))
            .map_err(|e| format!("{}: {}", show, e))?;
        if is_x86_elf(&head) || head.starts_with(b"!<arch>\n") {
            return Err(format!("{}: too large to scan", show));
        }
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {}", show, e))?;
    let mut r = ScanResult {
        file: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ..Default::default()
    };
    let mut x86 = false;
    match code::archive(&bytes) {
        Some(members) => {
            // The table of long member names, as GNU ar writes it.
            let mut long: &[u8] = &[];
            for (raw, mut data) in members.map_err(|e| format!("{}: {}", show, e))? {
                if raw == "//" {
                    long = data;
                }
                if matches!(raw.as_str(), "/" | "//" | "/SYM64/" | "__.SYMDEF") {
                    continue;
                }
                let name = member_name(&raw, long, &mut data);
                if data.is_empty() {
                    continue;
                }
                // A member that is not scanned is not clean: an object of
                // another kind, or code that does not exist yet (bitcode and
                // slim link-time-optimisation objects).
                let lto = || format!("{}: member {} holds link-time-optimisation code, which cannot be scanned (build without LTO)", show, name);
                if data.starts_with(b"BC\xc0\xde") || data.starts_with(&[0xde, 0xc0, 0x17, 0x0b]) {
                    return Err(lto());
                }
                let before = r.instructions;
                if !scan_bytes(data, profile_flags, Some(&name), undecodable_max, &mut r).map_err(|e| format!("{}({}): {}", show, name, e))? {
                    return Err(format!("{}: member {} is not an x86 object file that can be scanned", show, name));
                }
                if r.instructions == before && data.windows(9).any(|w| w == b".gnu.lto_") {
                    return Err(lto());
                }
                x86 = true;
            }
        }
        None => x86 = scan_bytes(&bytes, profile_flags, None, undecodable_max, &mut r).map_err(|e| format!("{}: {}", show, e))?,
    }
    Ok(x86.then_some(r))
}

/// Which of the instructions outside the target run only after a CPUID test of
/// what they need. `proofs` are the kinds of evidence that count.
pub fn prove(path: &Path, flags: &[String], proofs: &[String]) -> Result<Proof, String> {
    use crate::analyze::{analyze, Classes, GuardState};
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > crate::MAX_FILE_BYTES {
        return Err("not a file the analysis reads".to_string());
    }
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    if crate::code::archive(&b).is_some() {
        return archive_proof(path, flags);
    }
    let elf = crate::elf::Elf::parse(&b).ok_or("not an x86 ELF file the analysis can read")?;
    let rules = crate::rules::builtin();
    let a = analyze(&b, &elf, flags, &rules, &mut Classes::new());
    let mut p = Proof { outside: a.outside, ..Default::default() };
    let mut tests = BTreeSet::new();
    let mut sites: Vec<Site> = Vec::new();
    for f in &a.functions {
        for g in &f.sites {
            let key = g.features.join("+");
            // A proof that the report does not count (`level2::PROOFS`) is taken
            // only by who asks for it by name.
            let evidence = g.evidence.as_ref().or(g.origin_evidence.as_ref());
            if let Some(e) = evidence.filter(|e| proofs.iter().any(|p| p == e.kind)) {
                *p.guarded.entry(e.kind.to_string()).or_default().entry(key).or_insert(0) += g.count;
                tests.extend(e.tests.iter().cloned());
                continue;
            }
            let (state, code, text) = match (g.guard, &g.reason) {
                (GuardState::Unguarded, _) => ("unguarded", "no_guard", "this file has no CPU feature test at all".to_string()),
                (GuardState::Guarded, _) => (
                    "unknown",
                    "unknown_evidence",
                    "the analysis calls this guarded on evidence the server does not accept".to_string(),
                ),
                (GuardState::Unknown, Some(r)) => {
                    let more = match (&g.origin_evidence, &g.origin_reason) {
                        (Some(_), _) => "; a second proof would call it guarded, but it does not count yet".to_string(),
                        (None, Some(o)) => format!("; {}", o.text),
                        (None, None) => String::new(),
                    };
                    ("unknown", r.code, r.text.clone() + &more)
                }
                (GuardState::Unknown, None) => ("unknown", "no_proof", "no proof was made".to_string()),
            };
            let counts = if state == "unguarded" { &mut p.unguarded } else { &mut p.unknown };
            *counts.entry(key).or_insert(0) += g.count;
            *p.reasons.entry(code.to_string()).or_insert(0) += g.count;
            *p.mnemonics.entry(g.mnemonic.clone()).or_insert(0) += g.count;
            sites.push(Site {
                function: f.demangled.as_deref().map(clean),
                origin: origin(f.name.as_deref()),
                address: g.addresses.first().cloned().unwrap_or_default(),
                mnemonic: g.mnemonic.clone(),
                needs: g.features.clone(),
                count: g.count,
                state: state.to_string(),
                code: code.to_string(),
                text: clean(&text),
            });
        }
    }
    // Unguarded first; the report's order otherwise.
    sites.sort_by_key(|s| s.state != "unguarded");
    sites.truncate(LIST_MAX);
    p.sites = sites;
    p.tests = tests.into_iter().take(64).collect();
    p.findings = a
        .findings
        .iter()
        .take(LIST_MAX)
        .map(|f| clean(&format!("{} in {}: {}", f.code, f.function.as_deref().unwrap_or("?"), f.text)))
        .collect();
    Ok(p)
}

/// A static library is not linked, so nothing in it can be proven: every
/// instruction the scan counts stays unknown.
fn archive_proof(path: &Path, flags: &[String]) -> Result<Proof, String> {
    let r = file(path, &path.display().to_string(), flags, UNDECODABLE_MAX)?.ok_or("no x86 code")?;
    Ok(Proof {
        outside: r.outside,
        unknown: r.by_needs.clone(),
        reasons: [("relocatable_object".to_string(), r.outside)].into(),
        mnemonics: r.by_mnemonic.clone(),
        sites: r
            .violations
            .iter()
            .take(LIST_MAX)
            .map(|v| Site {
                function: v.function.as_deref().map(clean),
                origin: v.origin,
                address: v.address.clone(),
                mnemonic: clean(&v.instruction),
                needs: v.needs.clone(),
                count: 1,
                state: "unknown".to_string(),
                code: "relocatable_object".to_string(),
                text: "an object file is not linked: its branches lead nowhere yet".to_string(),
            })
            .collect(),
        ..Default::default()
    })
}
