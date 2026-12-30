//! ISA features of x86 instructions: one table from iced-x86's CPUID
//! features to the probe flags that allow them (the spelling of
//! `/proc/cpuinfo` and of KOVAL hardware profiles) and to LLVM's feature
//! name (the spelling of SWARog's rule files). The server's host ISA scan
//! and `swarog doctor` both use it, so there is one table.

use iced_x86::{CodeSize, CpuidFeature as C, Instruction, Mnemonic, OpKind};

/// What an instruction's CPUID feature means for the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// x86-64 baseline, or a hint-space encoding that executes as a NOP on
    /// CPUs without the feature: always allowed.
    Baseline,
    /// Allowed when the target has any of `probe`; `llvm` is the LLVM
    /// feature name SWARog's rules use (`None`: LLVM has no such feature).
    Feature {
        probe: &'static [&'static str],
        llvm: Option<&'static str>,
    },
    /// No supported target has it: always outside.
    Never,
}

/// The table. A feature missing here is `Need::Never`.
pub fn need(f: C) -> Need {
    let (probe, llvm): (&'static [&'static str], Option<&'static str>) = match f {
        C::INTEL8086
        | C::INTEL186
        | C::INTEL286
        | C::INTEL386
        | C::INTEL486
        | C::X64
        | C::CMOV
        | C::CX8
        | C::FPU
        | C::FPU287
        | C::FPU387
        | C::FXSR
        | C::MMX
        | C::SSE
        | C::SSE2
        | C::CPUID
        | C::MULTIBYTENOP
        | C::PAUSE
        | C::TSC
        | C::SYSCALL
        | C::CLFSH
        | C::SEP
        | C::MSR
        | C::RDPMC
        | C::CET_IBT
        | C::CET_SS
        | C::HLE
        | C::MPX => return Need::Baseline,
        C::SSE3 => (&["pni", "sse3"], Some("sse3")),
        C::SSSE3 => (&["ssse3"], Some("ssse3")),
        C::SSE4_1 => (&["sse4_1", "sse4.1"], Some("sse4.1")),
        C::SSE4_2 => (&["sse4_2", "sse4.2"], Some("sse4.2")),
        C::SSE4A => (&["sse4a"], Some("sse4a")),
        C::POPCNT => (&["popcnt"], Some("popcnt")),
        C::AVX => (&["avx"], Some("avx")),
        C::AVX2 => (&["avx2"], Some("avx2")),
        C::FMA => (&["fma"], Some("fma")),
        C::FMA4 => (&["fma4"], Some("fma4")),
        C::F16C => (&["f16c"], Some("f16c")),
        C::BMI1 => (&["bmi1"], Some("bmi")),
        C::BMI2 => (&["bmi2"], Some("bmi2")),
        C::LZCNT => (&["abm", "lzcnt"], Some("lzcnt")),
        C::MOVBE => (&["movbe"], Some("movbe")),
        C::AES => (&["aes"], Some("aes")),
        C::PCLMULQDQ => (&["pclmulqdq"], Some("pclmul")),
        C::SHA => (&["sha_ni", "sha"], Some("sha")),
        C::ADX => (&["adx"], Some("adx")),
        C::RDRAND => (&["rdrand"], Some("rdrnd")),
        C::RDSEED => (&["rdseed"], Some("rdseed")),
        C::RDTSCP => (&["rdtscp"], Some("rdtscp")),
        C::RDPID => (&["rdpid"], Some("rdpid")),
        C::XSAVE => (&["xsave"], Some("xsave")),
        C::XSAVEOPT => (&["xsaveopt"], Some("xsaveopt")),
        C::XSAVEC => (&["xsavec"], Some("xsavec")),
        C::XSAVES => (&["xsaves"], Some("xsaves")),
        C::FSGSBASE => (&["fsgsbase"], Some("fsgsbase")),
        C::CMPXCHG16B => (&["cx16"], Some("cx16")),
        C::CLFLUSHOPT => (&["clflushopt"], Some("clflushopt")),
        C::CLWB => (&["clwb"], Some("clwb")),
        C::RTM => (&["rtm"], Some("rtm")),
        C::PREFETCHW => (&["3dnowprefetch", "prefetchw"], Some("prfchw")),
        C::MONITOR => (&["monitor"], None),
        C::MOVDIRI => (&["movdiri"], Some("movdiri")),
        C::MOVDIR64B => (&["movdir64b"], Some("movdir64b")),
        C::INVPCID => (&["invpcid"], Some("invpcid")),
        C::GFNI => (&["gfni"], Some("gfni")),
        C::VAES => (&["vaes"], Some("vaes")),
        C::VPCLMULQDQ => (&["vpclmulqdq"], Some("vpclmulqdq")),
        C::TBM => (&["tbm"], Some("tbm")),
        C::XOP => (&["xop"], Some("xop")),
        C::AVX_VNNI => (&["avx_vnni"], Some("avxvnni")),
        C::AVX512F => (&["avx512f"], Some("avx512f")),
        C::AVX512BW => (&["avx512bw"], Some("avx512bw")),
        C::AVX512CD => (&["avx512cd"], Some("avx512cd")),
        C::AVX512DQ => (&["avx512dq"], Some("avx512dq")),
        C::AVX512VL => (&["avx512vl"], Some("avx512vl")),
        C::AVX512_IFMA => (&["avx512ifma"], Some("avx512ifma")),
        C::AVX512_VBMI => (&["avx512vbmi"], Some("avx512vbmi")),
        C::AVX512_VBMI2 => (&["avx512_vbmi2"], Some("avx512vbmi2")),
        C::AVX512_VNNI => (&["avx512_vnni"], Some("avx512vnni")),
        C::AVX512_BITALG => (&["avx512_bitalg"], Some("avx512bitalg")),
        C::AVX512_VPOPCNTDQ => (&["avx512_vpopcntdq"], Some("avx512vpopcntdq")),
        C::AVX512_BF16 => (&["avx512_bf16"], Some("avx512bf16")),
        C::AVX512_FP16 => (&["avx512_fp16"], Some("avx512fp16")),
        C::AVX512_VP2INTERSECT => (&["avx512_vp2intersect"], Some("avx512vp2intersect")),
        C::AMX_TILE => (&["amx_tile"], Some("amx-tile")),
        C::AMX_INT8 => (&["amx_int8"], Some("amx-int8")),
        C::AMX_BF16 => (&["amx_bf16"], Some("amx-bf16")),
        // Linux lists neither in /proc/cpuinfo today: such an instruction then counts as missing
        C::AMX_FP16 => (&["amx_fp16"], Some("amx-fp16")),
        C::AMX_COMPLEX => (&["amx_complex"], Some("amx-complex")),
        C::SERIALIZE => (&["serialize"], Some("serialize")),
        C::WAITPKG => (&["waitpkg"], Some("waitpkg")),
        _ => return Need::Never,
    };
    Need::Feature { probe, llvm }
}

/// Probe flag(s) that allow an instruction of an iced CPUID feature, or
/// `None` for the x86-64 baseline (always allowed), or `Some(&[])` for
/// features no supported target has (always a violation). The form the
/// server's scan has always used.
pub fn feature_flags(f: C) -> Option<&'static [&'static str]> {
    match need(f) {
        Need::Baseline => None,
        Need::Feature { probe, .. } => Some(probe),
        Need::Never => Some(&[]),
    }
}

/// The name a missing feature is reported under (`avx2`, `sse4_1`,
/// `lzcnt`, `avx512_vnni`): iced's name in lower case. `[[swarog.exception]]`
/// entries in `koval.toml` use these names, so they must not change.
pub fn display_name(f: C) -> String {
    format!("{:?}", f).to_ascii_lowercase()
}

/// Probe flags of a feature by its `display_name`; `None` for names that are
/// not instruction features (`osxsave`, `os_ymm`) and for the baseline.
pub fn flags_of(name: &str) -> Option<&'static [&'static str]> {
    C::values()
        .find(|c| display_name(*c) == name)
        .and_then(feature_flags)
}

/// A missing feature of one instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub feature: C,
    /// `display_name(feature)`.
    pub name: String,
    pub llvm: Option<&'static str>,
}

/// The probe flag of what every x86-64 CPU has and a 32-bit one may lack.
fn flag_of_32_bit(f: C) -> Option<&'static str> {
    Some(match f {
        C::CMOV => "cmov",
        C::MMX => "mmx",
        C::SSE => "sse",
        C::SSE2 => "sse2",
        C::CLFSH => "clflush",
        _ => return None,
    })
}

/// A baseline feature (`Need::Baseline`) that this instruction still needs from this target: part of the
/// 64-bit baseline in 32-bit code, for a target given by a full flag list (it has `fpu`; the lists of named
/// CPUs leave the baseline out); or a shadow-stack write, which is no hint.
fn beyond_baseline(ins: &Instruction, f: C, flags: &[String]) -> bool {
    let has = |n: &str| flags.iter().any(|x| x == n);
    if f == C::CET_SS {
        use Mnemonic::*;
        return matches!(ins.mnemonic(), Wrssd | Wrssq | Wrussd | Wrussq | Setssbsy | Clrssbsy)
            && !has("user_shstk")
            && !has("shstk");
    }
    ins.code_size() == CodeSize::Code32 && has("fpu") && flag_of_32_bit(f).is_some_and(|n| !has(n))
}

/// The CPUID features of `ins` the target (its probe flags) lacks, in iced's
/// order. Empty when the target can execute it.
pub fn missing(ins: &Instruction, flags: &[String]) -> Vec<Missing> {
    let has = |names: &[&str]| names.iter().any(|n| flags.iter().any(|f| f == n));
    let mut out = Vec::new();
    for f in ins.cpuid_features() {
        match need(*f) {
            Need::Baseline if beyond_baseline(ins, *f, flags) => out.push(Missing {
                feature: *f,
                name: display_name(*f),
                llvm: None,
            }),
            Need::Baseline => {}
            Need::Feature { probe, .. } if has(probe) => {}
            Need::Feature { llvm, .. } => out.push(Missing {
                feature: *f,
                name: display_name(*f),
                llvm,
            }),
            Need::Never => out.push(Missing {
                feature: *f,
                name: display_name(*f),
                llvm: None,
            }),
        }
    }
    out
}

/// `tzcnt` (F3 0F BC) on a target without BMI1, missing nothing else: the
/// processor ignores the prefix and runs `bsf`, so the program goes on. For a
/// nonzero input the value is the same, the flags are not (`report::TZCNT_NOTE`
/// says what differs). LLVM emits these bytes on purpose as `rep bsf`, and
/// they cannot be told from a `tzcnt` somebody meant. The server's scan and
/// `check-isa.sh` report these as a note, not as a violation; doctor accepts
/// them too and says so.
pub fn is_tzcnt_on_non_bmi(ins: &Instruction, missing: &[Missing], flags: &[String]) -> bool {
    ins.mnemonic() == Mnemonic::Tzcnt
        && !flags.iter().any(|f| f == "bmi1")
        && missing.len() == 1
        && missing[0].name == "bmi1"
}

/// `prefetchw` (0F 0D /1, a memory operand) in 64-bit code on a target whose
/// profile lacks it: accepted as a hint, not a violation.
///
/// * AMD64 Architecture Programmer's Manual (publication 40332), volume 3,
///   "PREFETCH/PREFETCHW": supported when CPUID reports 3DNowPrefetch, **or
///   long mode**, or 3DNow!. That covers every AMD processor in 64-bit code.
/// * Intel 64 and IA-32 SDM (order number 325462): volume 2B, PREFETCHW is
///   "merely a hint and does not affect program behavior", `#UD` only with a
///   LOCK prefix; volume 3B, "Undefined Opcodes": the `0F 0D` opcodes that are
///   not otherwise defined behave as NOP. Reading this as "a processor from
///   before PREFETCHW runs it as NOP" is an inference: the text does not say
///   it for this instruction by name, and it was not tested on the earliest
///   Intel 64 processors.
///
/// So it is accepted only in 64-bit code, and only for a target that has SSSE3
/// (Core 2 or newer) or AMD's 3DNow! or 3DNowPrefetch. For a plain x86-64
/// target it stays a violation: nothing proves it for the first Intel 64
/// processors. In 32-bit code an AMD processor without 3DNow! raises `#UD`.
pub fn is_prefetchw_hint(ins: &Instruction, missing: &[Missing], flags: &[String]) -> bool {
    ins.mnemonic() == Mnemonic::Prefetchw
        && flags.iter().any(|f| ["ssse3", "3dnow", "3dnowprefetch"].contains(&f.as_str()))
        && ins.code_size() == CodeSize::Code64
        && ins.op0_kind() == OpKind::Memory
        && missing.len() == 1
        && missing[0].name == "prefetchw"
}

// ---------------------------------------------------------------------------
// Named targets
// ---------------------------------------------------------------------------

const CORE2: &[&str] = &["pni", "ssse3", "cx16", "lahf_lm", "monitor"];
const NEHALEM: &[&str] = &["sse4_1", "sse4_2", "popcnt", "rdtscp"];
const WESTMERE: &[&str] = &["pclmulqdq"];
const SANDYBRIDGE: &[&str] = &["avx", "xsave", "xsaveopt"];
const IVYBRIDGE: &[&str] = &["f16c", "rdrand", "fsgsbase"];
const HASWELL: &[&str] = &["avx2", "fma", "bmi1", "bmi2", "abm", "movbe", "invpcid"];
const BROADWELL: &[&str] = &["adx", "rdseed", "3dnowprefetch"];
const SKYLAKE: &[&str] = &["aes", "clflushopt", "xsavec", "xsaves"];
const SKYLAKE_AVX512: &[&str] = &[
    "avx512f", "avx512cd", "avx512bw", "avx512dq", "avx512vl", "clwb", "pku",
];
const V2: &[&str] = &[
    "cx16", "lahf_lm", "popcnt", "pni", "ssse3", "sse4_1", "sse4_2",
];
const V3: &[&str] = &[
    "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe", "xsave",
];
const V4: &[&str] = &["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"];

/// The CPU names `--target` accepts, as LLVM's `-march` defines them (the
/// CPU a SWARog build targets, `SWAROG_TARGET_CPU`). LLVM leaves AES out of
/// Westmere to Broadwell (some models lack it); a real chip that has it is
/// described by its hardware profile instead. `rdtscp` and `monitor`, which
/// LLVM does not model, are added for the CPUs that have them.
pub const CPU_NAMES: &[&str] = &[
    "x86-64",
    "x86-64-v2",
    "x86-64-v3",
    "x86-64-v4",
    "core2",
    "nehalem",
    "westmere",
    "sandybridge",
    "ivybridge",
    "haswell",
    "broadwell",
    "skylake",
    "skylake-avx512",
];

/// Probe flags of a named CPU (see `CPU_NAMES`); `None` for an unknown name.
pub fn cpu_flags(name: &str) -> Option<Vec<String>> {
    let parts: &[&[&str]] = match name {
        "x86-64" => &[],
        "x86-64-v2" => &[V2],
        "x86-64-v3" => &[V2, V3],
        "x86-64-v4" => &[V2, V3, V4],
        "core2" => &[CORE2],
        "nehalem" | "corei7" => &[CORE2, NEHALEM],
        "westmere" => &[CORE2, NEHALEM, WESTMERE],
        "sandybridge" | "corei7-avx" => &[CORE2, NEHALEM, WESTMERE, SANDYBRIDGE],
        "ivybridge" | "core-avx-i" => &[CORE2, NEHALEM, WESTMERE, SANDYBRIDGE, IVYBRIDGE],
        "haswell" | "core-avx2" => &[CORE2, NEHALEM, WESTMERE, SANDYBRIDGE, IVYBRIDGE, HASWELL],
        "broadwell" => &[
            CORE2,
            NEHALEM,
            WESTMERE,
            SANDYBRIDGE,
            IVYBRIDGE,
            HASWELL,
            BROADWELL,
        ],
        "skylake" => &[
            CORE2,
            NEHALEM,
            WESTMERE,
            SANDYBRIDGE,
            IVYBRIDGE,
            HASWELL,
            BROADWELL,
            SKYLAKE,
        ],
        "skylake-avx512" => &[
            CORE2,
            NEHALEM,
            WESTMERE,
            SANDYBRIDGE,
            IVYBRIDGE,
            HASWELL,
            BROADWELL,
            SKYLAKE,
            SKYLAKE_AVX512,
        ],
        _ => return None,
    };
    let mut v: Vec<String> = parts
        .iter()
        .flat_map(|p| p.iter().map(|s| s.to_string()))
        .collect();
    v.sort();
    v.dedup();
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::{Decoder, DecoderOptions};

    fn decode(b: &[u8]) -> Instruction {
        Decoder::new(64, b, DecoderOptions::NONE).decode()
    }

    #[test]
    fn the_baseline_is_that_of_the_target() {
        let list = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let in32 = |b: &[u8]| Decoder::new(32, b, DecoderOptions::NONE).decode();
        let names = |i: &Instruction, f: &[String]| missing(i, f).into_iter().map(|m| m.name).collect::<Vec<_>>();
        let addpd = [0x66, 0x0f, 0x58, 0xc1];
        let p3 = list("fpu mmx sse cmov cx8 fxsr");
        assert_eq!(names(&in32(&addpd), &p3), ["sse2"]);
        assert!(names(&in32(&addpd), &list("fpu mmx sse sse2 cmov")).is_empty());
        // 64-bit code, a partial list and a named CPU: SSE2 is there
        assert!(names(&decode(&addpd), &p3).is_empty());
        assert!(names(&in32(&addpd), &list("sse")).is_empty());
        assert!(names(&in32(&addpd), &cpu_flags("core2").unwrap()).is_empty());
        // endbr64 and rdsspq are hints; wrssq is not
        assert!(names(&decode(&[0xf3, 0x0f, 0x1e, 0xfa]), &p3).is_empty());
        assert!(names(&decode(&[0xf3, 0x48, 0x0f, 0x1e, 0xc8]), &p3).is_empty());
        assert_eq!(names(&decode(&[0x48, 0x0f, 0x38, 0xf6, 0x07]), &p3), ["cet_ss"]);
        assert!(names(&decode(&[0x48, 0x0f, 0x38, 0xf6, 0x07]), &list("fpu user_shstk")).is_empty());
    }

    #[test]
    fn llvm_names_are_the_rule_spelling() {
        assert_eq!(
            need(C::BMI1),
            Need::Feature {
                probe: &["bmi1"],
                llvm: Some("bmi")
            }
        );
        assert!(matches!(
            need(C::PCLMULQDQ),
            Need::Feature {
                llvm: Some("pclmul"),
                ..
            }
        ));
        assert!(matches!(
            need(C::RDRAND),
            Need::Feature {
                llvm: Some("rdrnd"),
                ..
            }
        ));
        assert_eq!(need(C::SSE2), Need::Baseline);
        assert_eq!(feature_flags(C::SSE2), None);
        assert_eq!(feature_flags(C::AMX_TILE), Some(&["amx_tile"][..]));
        assert_eq!(feature_flags(C::CLZERO), Some(&[][..]));
    }

    #[test]
    fn ivybridge_lacks_avx2_and_lzcnt_but_not_avx() {
        let ivb = cpu_flags("ivybridge").unwrap();
        let vpaddd = decode(&[0xc5, 0xf5, 0xfe, 0xc2]);
        let vaddps = decode(&[0xc5, 0xf4, 0x58, 0xc2]);
        let lzcnt = decode(&[0xf3, 0x0f, 0xbd, 0xc1]);
        let tzcnt = decode(&[0xf3, 0x0f, 0xbc, 0xc1]);
        assert_eq!(
            missing(&vpaddd, &ivb)
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            ["avx2"]
        );
        assert!(missing(&vaddps, &ivb).is_empty());
        assert_eq!(missing(&lzcnt, &ivb)[0].llvm, Some("lzcnt"));
        let m = missing(&tzcnt, &ivb);
        assert!(is_tzcnt_on_non_bmi(&tzcnt, &m, &ivb));
        let hsw = cpu_flags("haswell").unwrap();
        assert!(missing(&vpaddd, &hsw).is_empty() && missing(&lzcnt, &hsw).is_empty());
        assert!(cpu_flags("pentium9").is_none());
        for n in CPU_NAMES {
            assert!(cpu_flags(n).is_some(), "{n}");
        }
    }
}
