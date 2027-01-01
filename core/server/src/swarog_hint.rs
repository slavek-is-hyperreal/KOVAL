//! What a Rust project that is only scanned (`enable = "scan"`, its default) is
//! told when the result has instructions the target lacks: whether SWARog can
//! help, and how to switch it on. Advice only: nothing is switched on here.
//!
//! `build_metadata.swarog.hint` carries the fields for programs (the CLI makes
//! its own translated text of them); [`Hint::text`] is the English warning.

use std::collections::BTreeSet;

use schema::scan::Origin;
use serde::Serialize;

use crate::said::{said, Said};
use crate::swarog::{ScanResult, Violation};

/// Start of the warning; `koval` leaves that warning out and says it in the
/// person's language (`clients/cli/src/render.rs`).
pub const PREFIX: &str = "SWARog hint: ";

/// Features, as the scan names them, that the rules of `plugins/swarog/rules` lower, or
/// that LLVM compiles without the instruction once the pass removes the feature.
const REPLACEABLE: &[&str] = &[
    "aes", "amx_bf16", "amx_complex", "amx_fp16", "amx_int8", "amx_tile", "avx", "avx2", "avx512f", "avx512vl", "avx512bw", "avx512cd", "avx512dq", "avx512_ifma",
    "avx512_bf16", "avx512_bitalg", "avx512_fp16", "avx512_vbmi", "avx512_vbmi2", "avx512_vnni",
    "avx512_vp2intersect", "bmi1", "bmi2", "cmov", "cldemote", "d3now", "f16c", "fma", "fma4", "gfni",
    "lzcnt", "movbe", "pclmulqdq", "popcnt", "rdpid", "rdrand", "rdtscp", "sha", "sha512", "sm3", "sm4",
    "sse", "sse2", "sse3", "sse4_1", "sse4_2", "ssse3", "tbm", "vaes", "vpclmulqdq",
];
/// Lowered only with an opt-in (rule action "opt-in"): `(feature, key)`.
const WITH_OPT_IN: &[(&str, &str)] = &[
    ("clflushopt", "clflush-nop"),
    ("clwb", "clflush-nop"),
    ("rdseed", "rdseed-getrandom"),
    ("rtm", "rtm-abort"),
];
/// The pass refuses their intrinsics.
const NO_REPLACEMENT: &[&str] = &[
    "clzero", "cmpccxadd", "enqcmd",
    "fsgsbase", "fxsr", "invpcid", "kl", "lwp", "movdir64b", "movdiri", "monitorx", "pku", "ptwrite",
    "rao_int", "rdpru", "serialize", "tsxldtrk", "uintr", "waitpkg", "wbnoinvd", "wide_kl", "xsave",
    "xsavec", "xsaveopt", "xsaves", "cet_ss", "monitor",
];
/// Above the baseline of 32-bit code only: there the precompiled `core` and
/// `std` may hold them too.
const STD_32_BIT: &[&str] = &["cmov", "sse", "sse2"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hint {
    /// `can_help`, `may_help` or `cannot_help`.
    pub verdict: &'static str,
    /// Stable codes: `no_swarog_in_image`, `swarog_plugin_stopped`, `image_unreadable`,
    /// `no_replacement`, `unknown_features`, `opt_in`, `precompiled_std`,
    /// `std_32_bit`, `outside_rust_code`, `no_symbols`, `not_all_listed`,
    /// `not_fully_checked`.
    pub reasons: Vec<&'static str>,
    pub features_without_replacement: Vec<String>,
    /// Keys of `[swarog] allow` that the instructions need.
    pub opt_ins: Vec<&'static str>,
    /// What to put in `koval.toml`; absent when SWARog cannot help.
    pub koval_toml: Option<String>,
    /// Flags of `koval build` that do the same for one build; absent when a
    /// request cannot ask for what is needed.
    pub build_option: Option<String>,
    /// Why the plugin with SWARog is not used, with `swarog_plugin_stopped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_stopped: Option<Said>,
}

/// `image` is whether the build image has SWARog (`Err`: it could not be read);
/// `scans` are the findings that nothing accepted; `unread`: a returned file
/// could not be scanned. `None` when no file has an instruction outside the
/// target.
pub fn hint(scans: &[ScanResult], image: Result<bool, ()>, pgo: bool, unread: bool) -> Option<Hint> {
    if scans.iter().all(|r| r.outside == 0) {
        return None;
    }
    let mut without = BTreeSet::new();
    let mut opt_ins = BTreeSet::new();
    let (mut unknown, mut any_replaceable, mut std_32_bit) = (false, false, false);
    // A target that has the tiles of AMX and lacks one of its products: software cannot reach the processor's
    // tiles, so the pass refuses. Code with a product also loads tiles; when no tile instruction is outside
    // the target, the target has them.
    let has_tiles = !scans.iter().flat_map(|r| r.by_needs.keys()).any(|n| n.split('+').any(|f| f == "amx_tile"));
    // `by_needs` is complete; `violations` holds the first of each file.
    for needs in scans.iter().filter(|r| r.outside > 0).flat_map(|r| r.by_needs.keys()) {
        // Every feature of the set must have a replacement.
        let mut all = true;
        for f in needs.split('+') {
            std_32_bit |= STD_32_BIT.contains(&f);
            if NO_REPLACEMENT.contains(&f) || (has_tiles && f.starts_with("amx_")) {
                without.insert(f.to_string());
                all = false;
            } else if let Some((_, key)) = WITH_OPT_IN.iter().find(|(name, _)| *name == f) {
                opt_ins.insert(*key);
            } else if !REPLACEABLE.contains(&f) {
                unknown = true;
                all = false;
            }
        }
        any_replaceable |= all;
    }
    let listed: Vec<&Violation> = scans.iter().flat_map(|r| &r.violations).collect();
    let all_listed = scans.iter().all(|r| r.violations.iter().map(|v| v.count).sum::<u64>() >= r.outside);
    let has = |o: Origin| listed.iter().any(|v| v.origin == o);
    let only_precompiled = all_listed && !listed.is_empty() && listed.iter().all(|v| v.origin == Origin::Precompiled);
    // The pass refuses to compile these (`KV-B0003`, which `on_violation` does
    // not change), unless all of them are in code it never sees.
    let refused = |v: &&&Violation| v.needs.iter().any(|f| without.contains(f));
    let refuses = !without.is_empty() && !(all_listed && listed.iter().filter(refused).all(|v| v.origin == Origin::Precompiled));
    let incomplete = unread || scans.iter().any(ScanResult::not_fully_checked);

    let mut reasons = Vec::new();
    for (yes, code) in [
        (image == Ok(false), "no_swarog_in_image"),
        (image.is_err(), "image_unreadable"),
        (!without.is_empty(), "no_replacement"),
        (unknown, "unknown_features"),
        (!opt_ins.is_empty(), "opt_in"),
        (has(Origin::Precompiled), "precompiled_std"),
        (std_32_bit, "std_32_bit"),
        (has(Origin::Other), "outside_rust_code"),
        (has(Origin::NoName), "no_symbols"),
        (!all_listed, "not_all_listed"),
        (incomplete, "not_fully_checked"),
    ] {
        if yes {
            reasons.push(code);
        }
    }
    // Everything is where the SWARog build reaches it, or known not to be.
    let told = all_listed && !unknown && !incomplete && !std_32_bit && !has(Origin::Other) && !has(Origin::NoName);
    let verdict = if image == Ok(false) || refuses || only_precompiled || (!any_replaceable && !unknown) {
        "cannot_help"
    } else if image == Ok(true) && told && has(Origin::Rust) {
        "can_help"
    } else {
        "may_help"
    };
    // `auto` returns the plain build (or fails) when anything remains; only
    // `true` with `warn` returns what SWARog did lower.
    let remainder = !told || has(Origin::Precompiled);
    let opt_ins: Vec<&'static str> = opt_ins.into_iter().collect();
    let (mut koval_toml, mut build_option) = (None, None);
    if verdict != "cannot_help" {
        let mut t = String::from("[swarog]\nenable = ");
        t.push_str(if remainder || pgo { "true" } else { "\"auto\"" });
        if remainder {
            t.push_str("\non_violation = \"warn\"");
        }
        if !opt_ins.is_empty() {
            let keys: Vec<String> = opt_ins.iter().map(|k| format!("\"{k}\"")).collect();
            t.push_str(&format!("\nallow = [{}]", keys.join(", ")));
        }
        koval_toml = Some(t);
        if !remainder && !pgo {
            let allow: String = opt_ins.iter().map(|k| format!(" --swarog-allow {k}")).collect();
            build_option = Some(format!("--swarog auto{allow}"));
        }
    }
    Some(Hint { verdict, reasons, features_without_replacement: without.into_iter().collect(), opt_ins, koval_toml, build_option, plugin_stopped: None })
}

impl Hint {
    /// The same when not the image lacks SWARog, but its plugin is not used.
    pub fn because(mut self, stopped: Option<&Said>) -> Hint {
        if let Some(why) = stopped {
            for r in self.reasons.iter_mut().filter(|r| **r == "no_swarog_in_image") {
                *r = "swarog_plugin_stopped";
                self.plugin_stopped = Some(why.clone());
            }
        }
        self
    }

    /// The warning. `koval` says the same from the fields.
    pub fn text(&self) -> Said {
        let mut t = Said::from(PREFIX);
        t.push(match self.verdict {
            "can_help" => said!("SWARog can be switched on for this project to replace these instructions (by default a Rust project is only checked)."),
            "may_help" => said!("SWARog can be switched on for this project, but it may not remove all of these instructions."),
            _ => said!("switching SWARog on would not help here."),
        });
        for reason in &self.reasons {
            t.push("\n");
            t.push(match *reason {
                "no_swarog_in_image" => said!("The server's Rust build image has no SWARog."),
                "swarog_plugin_stopped" => said!("This server cannot use SWARog now: {why}.", why = self.plugin_stopped.clone().unwrap_or_else(|| "?".into())),
                "image_unreadable" => said!("The server could not tell whether its Rust build image has SWARog."),
                "no_replacement" => said!("SWARog has no replacement for: {features}.", features = self.features_without_replacement.join(", ")),
                "unknown_features" => said!("For some of the features it is not known whether SWARog replaces them."),
                "opt_in" => said!("Some need an opt-in that changes what the program does: {opt_ins} (see docs/koval-toml.md).", opt_ins = self.opt_ins.join(", ")),
                "precompiled_std" => said!("Some are in the precompiled part of the standard library, which SWARog does not reach."),
                "std_32_bit" => said!("On a CPU without CMOV or SSE2 the precompiled standard library may hold such instructions too, which SWARog does not reach."),
                "not_all_listed" => said!("There are more places than were examined, so where all of them come from is unknown."),
                "not_fully_checked" => said!("Part of the result could not be checked, and SWARog does not change that."),
                "outside_rust_code" => said!("Some are not in Rust functions (C or assembly built with the project, or a #[no_mangle] function): SWARog may not reach them."),
                _ => said!("Some are in code without function names, so where they come from is unknown."),
            });
        }
        if let Some(toml) = &self.koval_toml {
            t.push(said!("\nSWARog does not reach prebuilt objects. In .S files it replaces only ordinary instructions and SSE3 to SSE4.2, in inline assembly only blocks of one such instruction, if the build image is new enough.\nIn koval.toml (change the [swarog] table if the project has one):\n"));
            t.push(toml.as_str());
            if let Some(option) = &self.build_option {
                t.push(said!("\nOr for one build: koval build <project> {option}", option));
            }
            t.push(if toml.contains("on_violation") {
                said!("\nWhat remains outside the target stays a warning; if SWARog refuses an instruction, the build fails (KV-B0003) and you can take these lines out again.")
            } else {
                said!("\nIf instructions outside the target remain after that, the job fails (KV-B0002).")
            });
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarog_doctor::scan::origin;
    use crate::swarog::{apply_request, parse_policy_or, Enable, OnViolation};
    use std::path::Path;

    const RUST: &str = "_ZN3app6kernel17h0123456789abcdefE";
    const STD: &str = "_ZN17compiler_builtins4math14fmaf_with_fma17h0123456789abcdefE";

    fn found(sites: &[(Option<&str>, &str)]) -> Vec<ScanResult> {
        let mut r = ScanResult { file: "app".into(), outside: sites.len() as u64, ..Default::default() };
        for (function, needs) in sites {
            *r.by_needs.entry(needs.to_string()).or_default() += 1;
            r.violations.push(Violation {
                address: "0x1".into(),
                instruction: "x".into(),
                needs: needs.split('+').map(String::from).collect(),
                function: function.map(String::from),
                guard: None,
                reason: None,
                origin: origin(*function),
                count: 1,
            });
        }
        vec![r]
    }

    fn of(sites: &[(Option<&str>, &str)]) -> Hint {
        hint(&found(sites), Ok(true), false, false).unwrap()
    }

    #[test]
    fn replaceable_instructions_in_rust_code_name_auto_and_both_ways_work() {
        let h = of(&[(Some(RUST), "avx2"), (Some(RUST), "lzcnt")]);
        assert_eq!((h.verdict, h.reasons.len()), ("can_help", 0), "{h:?}");
        assert_eq!(h.koval_toml.as_deref(), Some("[swarog]\nenable = \"auto\""));
        assert_eq!(h.build_option.as_deref(), Some("--swarog auto"));
        let p = parse_policy_or(h.koval_toml.as_deref().unwrap(), Enable::Scan).unwrap();
        assert_eq!(p.enable, Enable::Auto);
        let mut p = parse_policy_or("", Enable::Scan).unwrap();
        let request = schema::SwarogRequest { enable: Some(schema::SwarogEnable::Mode("auto".into())), allow: None };
        apply_request(&mut p, &request).unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::Auto, OnViolation::Error));
        let t = h.text();
        assert!(t.starts_with(PREFIX) && t.contains("\n[swarog]\nenable = \"auto\"\n") && t.contains("--swarog auto"), "{t:?}");
    }

    /// A plugin that is off is the reason then, and not the image.
    #[test]
    fn a_plugin_that_is_not_used_is_named() {
        let h = |image| hint(&found(&[(Some(RUST), "avx2")]), image, false, false).unwrap();
        let why = "the plugin swarog 0.1.0 is blocked on this server";
        let said = Said::from(why);
        let stopped = h(Ok(false)).because(Some(&said));
        assert_eq!((stopped.verdict, stopped.reasons.as_slice(), stopped.plugin_stopped.as_deref()), ("cannot_help", ["swarog_plugin_stopped"].as_slice(), Some(why)));
        assert!(stopped.text().contains(why) && !stopped.text().contains("build image has no SWARog"), "{:?}", stopped.text());
        let lacking = h(Ok(false)).because(None);
        assert_eq!((lacking.reasons.as_slice(), serde_json::to_value(&lacking).unwrap().get("plugin_stopped")), (["no_swarog_in_image"].as_slice(), None));
        assert_eq!(h(Ok(true)).because(Some(&said)).plugin_stopped, None);
    }

    #[test]
    fn no_replacement_is_said_and_nothing_is_suggested() {
        for h in [of(&[(Some(RUST), "movdiri")]), of(&[(Some(RUST), "movdiri+avx512f")])] {
            assert_eq!((h.verdict, &h.koval_toml, &h.build_option), ("cannot_help", &None, &None), "{h:?}");
            assert_eq!(h.features_without_replacement, ["movdiri"]);
            assert!(h.text().contains("no replacement for: movdiri") && !h.text().contains("enable ="));
        }
    }

    #[test]
    fn the_precompiled_library_alone_cannot_be_helped_and_mixed_needs_warn() {
        let h = of(&[(Some(STD), "fma4")]);
        assert_eq!((h.verdict, h.reasons.as_slice()), ("cannot_help", ["precompiled_std"].as_slice()), "{h:?}");
        assert_eq!(h.koval_toml, None);
        let h = of(&[(Some(STD), "fma"), (Some(RUST), "avx2")]);
        assert_eq!(h.verdict, "can_help");
        assert_eq!(h.koval_toml.as_deref(), Some("[swarog]\nenable = true\non_violation = \"warn\""));
        assert_eq!(h.build_option, None, "a request cannot set on_violation");
        let p = parse_policy_or(h.koval_toml.as_deref().unwrap(), Enable::Scan).unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::On, OnViolation::Warn));
        // Code of std compiled into the project is not the precompiled part.
        assert_eq!(of(&[(Some("_ZN4core9core_arch3x8617h0123456789abcdefE"), "avx2")]).verdict, "can_help");
    }

    /// The pass would refuse to compile, so following advice would break the job.
    #[test]
    fn a_refused_feature_beside_replaceable_ones_suggests_nothing() {
        let h = of(&[(Some(RUST), "avx2"), (Some(RUST), "movdiri")]);
        assert_eq!((h.verdict, &h.koval_toml), ("cannot_help", &None), "{h:?}");
        // In the precompiled library the pass never sees it.
        let h = of(&[(Some(RUST), "avx2"), (Some(STD), "xsave")]);
        assert_eq!((h.verdict, h.koval_toml.as_deref()), ("can_help", Some("[swarog]\nenable = true\non_violation = \"warn\"")), "{h:?}");
    }

    #[test]
    fn amx_helps_a_target_without_tiles_and_not_one_that_lacks_only_a_product() {
        let h = of(&[(Some(RUST), "amx_tile"), (Some(RUST), "amx_fp16")]);
        assert_eq!((h.verdict, h.koval_toml.as_deref()), ("can_help", Some("[swarog]\nenable = \"auto\"")), "{h:?}");
        let h = of(&[(Some(RUST), "amx_fp16"), (Some(RUST), "avx2")]);
        assert_eq!((h.verdict, &h.koval_toml), ("cannot_help", &None), "{h:?}");
        assert_eq!(h.features_without_replacement, ["amx_fp16"]);
    }

    #[test]
    fn a_group_of_sites_counts_as_its_instructions() {
        let mut scans = found(&[(Some(STD), "fma4")]);
        scans[0].outside = 3;
        scans[0].violations[0].count = 3;
        let h = hint(&scans, Ok(true), false, false).unwrap();
        assert_eq!((h.verdict, h.reasons.as_slice()), ("cannot_help", ["precompiled_std"].as_slice()), "{h:?}");
    }

    #[test]
    fn mixed_origins_and_unchecked_parts_do_not_get_auto() {
        let warn = Some("[swarog]\nenable = true\non_violation = \"warn\"");
        for other in [Some("asm_kernel"), None] {
            let h = of(&[(Some(RUST), "avx2"), (other, "avx2")]);
            assert_eq!((h.verdict, h.koval_toml.as_deref(), &h.build_option), ("may_help", warn, &None), "{h:?}");
            assert!(h.text().contains("KV-B0003"), "{:?}", h.text());
        }
        let s = found(&[(Some(RUST), "avx2")]);
        let h = hint(&s, Ok(true), false, true).unwrap();
        assert_eq!((h.verdict, h.koval_toml.as_deref()), ("may_help", warn), "{h:?}");
        let mut cut = s.clone();
        cut[0].walk_cut = true;
        assert_eq!(hint(&cut, Ok(true), false, false).unwrap().verdict, "may_help");
        assert_eq!(of(&[(Some(RUST), "sse2")]).verdict, "may_help");
        // LTO's suffix does not turn Rust into something else.
        assert_eq!(origin(Some("_ZN3app6kernel17h0123456789abcdefE.llvm.123")), Origin::Rust);
    }

    #[test]
    fn what_cannot_be_told_is_not_promised() {
        for (site, code) in [(Some("asm_kernel"), "outside_rust_code"), (Some("_ZN3app6kernelEv"), "outside_rust_code"), (None, "no_symbols")] {
            let h = of(&[(site, "avx2")]);
            assert_eq!((h.verdict, h.reasons.as_slice()), ("may_help", [code].as_slice()), "{h:?}");
            assert!(h.koval_toml.as_deref().is_some_and(|t| t.contains("warn")));
        }
        assert_eq!(of(&[(Some(RUST), "something_new")]).verdict, "may_help");
        // More findings than the file lists: the rest may be anywhere.
        let mut scans = found(&[(Some(STD), "fma")]);
        scans[0].outside = 50;
        assert_eq!(hint(&scans, Ok(true), false, false).unwrap().verdict, "may_help");
    }

    #[test]
    fn the_image_opt_ins_pgo_and_a_clean_result() {
        let s = found(&[(Some(RUST), "avx2")]);
        let none = hint(&s, Ok(false), false, false).unwrap();
        assert_eq!((none.verdict, &none.koval_toml), ("cannot_help", &None));
        assert!(none.text().contains("image has no SWARog"));
        let unread = hint(&s, Err(()), false, false).unwrap();
        assert_eq!((unread.verdict, unread.reasons.as_slice()), ("may_help", ["image_unreadable"].as_slice()));
        let pgo = hint(&s, Ok(true), true, false).unwrap();
        assert_eq!(pgo.koval_toml.as_deref(), Some("[swarog]\nenable = true"));
        assert_eq!(pgo.build_option, None);
        let rtm = of(&[(Some(RUST), "rtm")]);
        assert_eq!(rtm.build_option.as_deref(), Some("--swarog auto --swarog-allow rtm-abort"));
        assert_eq!(parse_policy_or(rtm.koval_toml.as_deref().unwrap(), Enable::Scan).unwrap().allow, ["rtm-abort"]);
        assert!(hint(&[ScanResult::default()], Ok(true), false, false).is_none());
    }

    /// The tables against the rules they summarise, under the scan's names.
    #[test]
    fn the_feature_tables_agree_with_the_rule_files() {
        let scan_name = |rule: &str| match rule {
            "sse4.1" => "sse4_1".to_string(),
            "sse4.2" | "crc32" => "sse4_2".to_string(),
            "bmi" => "bmi1".to_string(),
            "rdrnd" => "rdrand".to_string(),
            "pclmul" => "pclmulqdq".to_string(),
            "3dnow" => "d3now".to_string(),
            "shstk" => "cet_ss".to_string(),
            "usermsr" => "user_msr".to_string(),
            "mwaitx" => "monitorx".to_string(),
            "raoint" => "rao_int".to_string(),
            "widekl" => "wide_kl".to_string(),
            r if r.starts_with("avx512") && r.len() > 7 && !["avx512bw", "avx512cd", "avx512dq", "avx512vl", "avx512er", "avx512pf"].contains(&r) => {
                format!("avx512_{}", &r[6..])
            }
            r => r.replace('-', "_"),
        };
        let mut lowered = BTreeSet::new();
        let mut refused = BTreeSet::new();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for entry in std::fs::read_dir(repo.join("plugins/swarog/rules")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "automagicon") {
                continue;
            }
            let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            for rule in file["rules"].as_array().unwrap() {
                // These work in assembly files only. The compiler pass, which Rust code goes
                // through, has nothing for them, and the feature does not say where the code is from.
                if rule["layer"] == "asm" {
                    continue;
                }
                let requires = rule["requires"].as_str().unwrap_or("");
                // Only the single features: a combination follows from its parts.
                if requires.contains(['+', '|']) {
                    continue;
                }
                let name = scan_name(requires);
                match rule["action"].as_str().unwrap() {
                    "lower" => {
                        lowered.insert(name);
                    }
                    "opt-in" => {
                        let key = rule["opt_in"]["key"].as_str().unwrap();
                        assert!(WITH_OPT_IN.contains(&(name.as_str(), key)), "{name} needs {key}");
                    }
                    "error" => {
                        refused.insert(name);
                    }
                    _ => {}
                }
            }
        }
        // 10.x names of AVX10 and the newest AMX sets are not features the scan reports.
        let unreported = ["amx_fp8", "amx_movrs"];
        for name in lowered.iter().filter(|n| !n.starts_with("avx10") && !n.starts_with("avxvnni") && !n.starts_with("avxne") && !unreported.contains(&n.as_str())) {
            assert!(REPLACEABLE.contains(&name.as_str()), "{name} is lowered by a rule");
        }
        for name in NO_REPLACEMENT {
            assert!(!lowered.contains(*name), "{name} has a lowering");
        }
        for name in refused.difference(&lowered).filter(|n| !["cet_ss", "user_msr"].contains(&n.as_str())) {
            assert!(NO_REPLACEMENT.contains(&name.as_str()), "{name} is only refused");
        }
        // Every name of the tables is one the scan can report.
        for name in REPLACEABLE.iter().chain(NO_REPLACEMENT).chain(WITH_OPT_IN.iter().map(|(n, _)| n)) {
            let known = iced_x86::CpuidFeature::values().any(|f| swarog_doctor::isa::display_name(f) == *name);
            assert!(known, "the scan reports no feature {name}");
        }
    }
}
