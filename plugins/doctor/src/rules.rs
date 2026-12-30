//! Classification of a missing feature set with SWARog's rule files
//! (`plugins/swarog/rules/*.automagicon`, compiled in).
//!
//! The rules are written per LLVM intrinsic; a binary shows instructions.
//! The mapping is therefore made on the feature level, never on the
//! mnemonic: the rules considered for an instruction are those with a
//! `requires` alternative that contains every feature the target lacks for
//! it. When those rules all agree the class is reliable; when they disagree,
//! or no rule names the features, the class is `unknown`. A binary cannot
//! show whether an instruction came from an intrinsic, from the compiler's
//! own code generation (removed by a rebuild for the target) or from inline
//! assembly (mostly not lowered), so `lowerable` means "SWARog's rules lower
//! every intrinsic of this feature", not a promise for this exact site.

use serde::Serialize;
use std::collections::BTreeSet;

/// The rule files, compiled in so that the classification is that of the
/// sources this binary was built from.
pub const RULE_FILES: &[(&str, &str)] = &[
    (
        "amx.automagicon",
        include_str!("../../swarog/rules/amx.automagicon"),
    ),
    (
        "asm.automagicon",
        include_str!("../../swarog/rules/asm.automagicon"),
    ),
    (
        "avx.automagicon",
        include_str!("../../swarog/rules/avx.automagicon"),
    ),
    (
        "avx512.automagicon",
        include_str!("../../swarog/rules/avx512.automagicon"),
    ),
    (
        "bf16.automagicon",
        include_str!("../../swarog/rules/bf16.automagicon"),
    ),
    (
        "bmi.automagicon",
        include_str!("../../swarog/rules/bmi.automagicon"),
    ),
    (
        "crypto.automagicon",
        include_str!("../../swarog/rules/crypto.automagicon"),
    ),
    (
        "float512.automagicon",
        include_str!("../../swarog/rules/float512.automagicon"),
    ),
    (
        "fma.automagicon",
        include_str!("../../swarog/rules/fma.automagicon"),
    ),
    (
        "fp16a.automagicon",
        include_str!("../../swarog/rules/fp16a.automagicon"),
    ),
    (
        "fp16b.automagicon",
        include_str!("../../swarog/rules/fp16b.automagicon"),
    ),
    (
        "intext.automagicon",
        include_str!("../../swarog/rules/intext.automagicon"),
    ),
    (
        "mem512.automagicon",
        include_str!("../../swarog/rules/mem512.automagicon"),
    ),
    (
        "sse.automagicon",
        include_str!("../../swarog/rules/sse.automagicon"),
    ),
    (
        "sse3avx.automagicon",
        include_str!("../../swarog/rules/sse3avx.automagicon"),
    ),
    (
        "system.automagicon",
        include_str!("../../swarog/rules/system.automagicon"),
    ),
    (
        "wide512.automagicon",
        include_str!("../../swarog/rules/wide512.automagicon"),
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    /// Alternatives of `requires` and `requires_narrow`, each a set of LLVM
    /// feature names.
    pub terms: Vec<BTreeSet<String>>,
    pub action: String,
    pub opt_in_key: Option<String>,
    pub opt_in_reason: Option<String>,
    pub reason: Option<String>,
}

fn parse_spec(spec: &str) -> Vec<BTreeSet<String>> {
    spec.split('|')
        .map(|alt| {
            alt.split('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect::<BTreeSet<_>>()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// Parses rule files (`(name, text)`); an error names the file.
pub fn parse(files: &[(&str, &str)]) -> Result<Vec<Rule>, String> {
    let mut out = Vec::new();
    for (name, text) in files {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
        if v["format"] != "automagicon" || v["version"] != 0 {
            return Err(format!("{name}: not an automagicon version 0 file"));
        }
        for r in v["rules"]
            .as_array()
            .ok_or_else(|| format!("{name}: no rules"))?
        {
            // Rules for assembly sources (swarog-as) say nothing about code a compiler made,
            // and a binary does not show which of the two an instruction is.
            if r["layer"] == "asm" {
                continue;
            }
            let s = |k: &str| r.get(k).and_then(|x| x.as_str()).map(String::from);
            let mut terms = parse_spec(&s("requires").unwrap_or_default());
            if let Some(n) = s("requires_narrow") {
                terms.extend(parse_spec(&n));
            }
            out.push(Rule {
                id: s("id").ok_or_else(|| format!("{name}: rule without id"))?,
                terms,
                action: s("action").ok_or_else(|| format!("{name}: rule without action"))?,
                opt_in_key: r
                    .get("opt_in")
                    .and_then(|o| o["key"].as_str())
                    .map(String::from),
                opt_in_reason: r
                    .get("opt_in")
                    .and_then(|o| o["reason"].as_str())
                    .map(String::from),
                reason: s("reason"),
            });
        }
    }
    Ok(out)
}

/// The compiled-in rules.
pub fn builtin() -> Vec<Rule> {
    parse(RULE_FILES).expect("compiled-in rule files parse")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Every matching rule lowers (`lower`, with or without an optional
    /// opt-in variant).
    Lowerable,
    /// Every matching rule needs an opt-in key (a stated semantic change).
    OptIn,
    /// Every matching rule is `error`: no software equivalent.
    Error,
    /// Every matching rule is `native`: SWARog keeps the instruction and has
    /// no lowering for a target without it.
    NoLowering,
    /// No rule, or rules that disagree.
    Unknown,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Lowerable => "lowerable",
            Class::OptIn => "opt_in",
            Class::Error => "error",
            Class::NoLowering => "no_lowering",
            Class::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Classification {
    pub class: Class,
    /// LLVM feature names the target lacks (the key the rules were matched on).
    pub llvm_features: Vec<String>,
    /// Ids of the rules that matched.
    pub rules: Vec<String>,
    /// Opt-in keys (`[swarog] allow`): required for `opt_in`, optional
    /// faster variants for `lowerable`.
    pub opt_in_keys: Vec<String>,
    /// Reasons given by `error` and `opt-in` rules.
    pub reasons: Vec<String>,
    /// Why the class is `unknown`, or other context.
    pub note: Option<String>,
}

/// Classifies one missing feature set (LLVM names; `None` entries are
/// features LLVM does not model).
pub fn classify(rules: &[Rule], missing_llvm: &[Option<&str>]) -> Classification {
    let mut c = Classification {
        class: Class::Unknown,
        llvm_features: missing_llvm
            .iter()
            .flatten()
            .map(|s| s.to_string())
            .collect(),
        rules: Vec::new(),
        opt_in_keys: Vec::new(),
        reasons: Vec::new(),
        note: None,
    };
    if missing_llvm.iter().any(|m| m.is_none()) || missing_llvm.is_empty() {
        c.note = Some("a missing feature has no LLVM name, so no rule can name it".into());
        return c;
    }
    let need: BTreeSet<String> = c.llvm_features.iter().cloned().collect();
    let matching: Vec<&Rule> = rules
        .iter()
        .filter(|r| r.terms.iter().any(|t| need.is_subset(t)))
        .collect();
    if matching.is_empty() {
        c.note = Some(format!(
            "no SWARog rule requires {}: such instructions come from the compiler's own code generation (a build for the target does not emit them) or from inline assembly (replaced only where a block is one instruction from a list)",
            c.llvm_features.join("+")
        ));
        return c;
    }
    let mut actions = BTreeSet::new();
    for r in &matching {
        c.rules.push(r.id.clone());
        actions.insert(r.action.as_str());
        if let Some(k) = &r.opt_in_key {
            if !c.opt_in_keys.contains(k) {
                c.opt_in_keys.push(k.clone());
            }
        }
        // The opt-in reason describes the weaker variant, which a `lower`
        // rule does not use by default.
        let opt_in_reason = r.opt_in_reason.as_ref().filter(|_| r.action == "opt-in");
        for reason in [r.reason.as_ref(), opt_in_reason].into_iter().flatten() {
            if !c.reasons.contains(reason) {
                c.reasons.push(reason.clone());
            }
        }
    }
    c.class = match actions.iter().copied().collect::<Vec<_>>().as_slice() {
        ["lower"] => Class::Lowerable,
        ["opt-in"] => Class::OptIn,
        ["error"] => Class::Error,
        ["native"] => Class::NoLowering,
        _ => {
            c.note = Some(format!(
                "the matching rules disagree ({})",
                actions.iter().copied().collect::<Vec<_>>().join(", ")
            ));
            Class::Unknown
        }
    };
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_file_is_compiled_in() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../swarog/rules");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".automagicon"))
            .collect();
        on_disk.sort();
        let built: Vec<String> = RULE_FILES.iter().map(|(n, _)| n.to_string()).collect();
        assert_eq!(on_disk, built, "add the new rule file to RULE_FILES");
        assert!(builtin().len() > 100);
    }

    #[test]
    fn classes_of_typical_features() {
        let r = builtin();
        let c = |m: &[&str]| classify(&r, &m.iter().map(|s| Some(*s)).collect::<Vec<_>>());
        assert_eq!(c(&["avx2"]).class, Class::Lowerable);
        let fma = c(&["fma"]);
        assert_eq!(fma.class, Class::Lowerable);
        assert_eq!(fma.opt_in_keys, ["fma-unfused"]);
        // The default lowering is exact: no warning about the variant.
        assert!(fma.reasons.is_empty());
        assert_eq!(c(&["pku"]).class, Class::Error);
        assert!(!c(&["pku"]).reasons.is_empty());
        // SWARog Runtime: the kernel answers; raw entropy only on request.
        assert_eq!(c(&["rdrnd"]).class, Class::Lowerable);
        assert_eq!(c(&["rdseed"]).class, Class::OptIn);
        assert_eq!(c(&["rtm"]).class, Class::OptIn);
        assert_eq!(c(&["avx512bf16", "avx512vl"]).class, Class::Lowerable);
        assert_eq!(c(&["avxneconvert"]).class, Class::Lowerable);
        assert_eq!(c(&["avx512er"]).class, Class::NoLowering);
        assert_eq!(c(&["avx512bw", "avx512vl"]).class, Class::Lowerable);
        // vpternlog and psraiq of AVX512F+VL are lowered, the rest is not: no verdict.
        let vl = c(&["avx512f", "avx512vl"]);
        assert_eq!(vl.class, Class::Unknown);
        assert!(vl.note.unwrap().contains("disagree"));
        let lz = c(&["lzcnt"]);
        assert_eq!(lz.class, Class::Unknown);
        assert!(lz.note.unwrap().contains("no SWARog rule"));
        assert_eq!(c(&["vaes"]).class, Class::Lowerable);
        assert_eq!(classify(&r, &[None]).class, Class::Unknown);
    }
}
