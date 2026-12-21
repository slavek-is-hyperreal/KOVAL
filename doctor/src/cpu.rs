//! CPU facts a program can learn with `cpuid` and `xgetbv`, as a bit set:
//! which output bit proves which feature, and which features imply others.

use iced_x86::CpuidFeature as C;

/// A set of facts that hold on this CPU. Facts never become false while a
/// program runs, so they can be stored, copied and tested later.
pub type Facts = u128;

/// "Cannot happen": implies every fact. Kept apart from real sets by the top
/// bit, which no feature uses.
pub const IMPOSSIBLE: Facts = !0;

pub fn impossible(f: Facts) -> bool {
    f >> 127 != 0
}

/// A fact set that says something about the CPU.
pub fn informative(f: Facts) -> bool {
    f != 0 && !impossible(f)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reg {
    Eax,
    Ebx,
    Ecx,
    Edx,
}
use Reg::*;

/// One `cpuid` output bit. Names are `isa::display_name`'s spelling.
pub struct Bit {
    pub name: &'static str,
    pub iced: Option<C>,
    pub leaf: u32,
    pub sub: u32,
    pub reg: Reg,
    pub bit: u32,
}

const fn b(name: &'static str, iced: Option<C>, leaf: u32, sub: u32, reg: Reg, bit: u32) -> Bit {
    Bit {
        name,
        iced,
        leaf,
        sub,
        reg,
        bit,
    }
}

const EXT: u32 = 0x8000_0001;

/// Intel SDM vol. 2A, CPUID; AMD APM vol. 3, appendix E (leaf 8000_0001h).
#[rustfmt::skip]
pub const BITS: &[Bit] = &[
    b("cx8", Some(C::CX8), 1, 0, Edx, 8),
    b("cmov", Some(C::CMOV), 1, 0, Edx, 15),
    b("mmx", Some(C::MMX), 1, 0, Edx, 23),
    b("fxsr", Some(C::FXSR), 1, 0, Edx, 24),
    b("sse", Some(C::SSE), 1, 0, Edx, 25),
    b("sse2", Some(C::SSE2), 1, 0, Edx, 26),
    b("sse3", Some(C::SSE3), 1, 0, Ecx, 0),
    b("pclmulqdq", Some(C::PCLMULQDQ), 1, 0, Ecx, 1),
    b("monitor", Some(C::MONITOR), 1, 0, Ecx, 3),
    b("ssse3", Some(C::SSSE3), 1, 0, Ecx, 9),
    b("fma", Some(C::FMA), 1, 0, Ecx, 12),
    b("cmpxchg16b", Some(C::CMPXCHG16B), 1, 0, Ecx, 13),
    b("sse4_1", Some(C::SSE4_1), 1, 0, Ecx, 19),
    b("sse4_2", Some(C::SSE4_2), 1, 0, Ecx, 20),
    b("movbe", Some(C::MOVBE), 1, 0, Ecx, 22),
    b("popcnt", Some(C::POPCNT), 1, 0, Ecx, 23),
    b("aes", Some(C::AES), 1, 0, Ecx, 25),
    b("xsave", Some(C::XSAVE), 1, 0, Ecx, 26),
    b("osxsave", None, 1, 0, Ecx, 27),
    b("avx", Some(C::AVX), 1, 0, Ecx, 28),
    b("f16c", Some(C::F16C), 1, 0, Ecx, 29),
    b("rdrand", Some(C::RDRAND), 1, 0, Ecx, 30),
    b("fsgsbase", Some(C::FSGSBASE), 7, 0, Ebx, 0),
    b("bmi1", Some(C::BMI1), 7, 0, Ebx, 3),
    b("hle", Some(C::HLE), 7, 0, Ebx, 4),
    b("avx2", Some(C::AVX2), 7, 0, Ebx, 5),
    b("bmi2", Some(C::BMI2), 7, 0, Ebx, 8),
    b("erms", None, 7, 0, Ebx, 9),
    b("invpcid", Some(C::INVPCID), 7, 0, Ebx, 10),
    b("rtm", Some(C::RTM), 7, 0, Ebx, 11),
    b("avx512f", Some(C::AVX512F), 7, 0, Ebx, 16),
    b("avx512dq", Some(C::AVX512DQ), 7, 0, Ebx, 17),
    b("rdseed", Some(C::RDSEED), 7, 0, Ebx, 18),
    b("adx", Some(C::ADX), 7, 0, Ebx, 19),
    b("avx512_ifma", Some(C::AVX512_IFMA), 7, 0, Ebx, 21),
    b("clflushopt", Some(C::CLFLUSHOPT), 7, 0, Ebx, 23),
    b("clwb", Some(C::CLWB), 7, 0, Ebx, 24),
    b("avx512pf", Some(C::AVX512PF), 7, 0, Ebx, 26),
    b("avx512er", Some(C::AVX512ER), 7, 0, Ebx, 27),
    b("avx512cd", Some(C::AVX512CD), 7, 0, Ebx, 28),
    b("sha", Some(C::SHA), 7, 0, Ebx, 29),
    b("avx512bw", Some(C::AVX512BW), 7, 0, Ebx, 30),
    b("avx512vl", Some(C::AVX512VL), 7, 0, Ebx, 31),
    b("prefetchwt1", Some(C::PREFETCHWT1), 7, 0, Ecx, 0),
    b("avx512_vbmi", Some(C::AVX512_VBMI), 7, 0, Ecx, 1),
    b("waitpkg", Some(C::WAITPKG), 7, 0, Ecx, 5),
    b("avx512_vbmi2", Some(C::AVX512_VBMI2), 7, 0, Ecx, 6),
    b("gfni", Some(C::GFNI), 7, 0, Ecx, 8),
    b("vaes", Some(C::VAES), 7, 0, Ecx, 9),
    b("vpclmulqdq", Some(C::VPCLMULQDQ), 7, 0, Ecx, 10),
    b("avx512_vnni", Some(C::AVX512_VNNI), 7, 0, Ecx, 11),
    b("avx512_bitalg", Some(C::AVX512_BITALG), 7, 0, Ecx, 12),
    b("avx512_vpopcntdq", Some(C::AVX512_VPOPCNTDQ), 7, 0, Ecx, 14),
    b("rdpid", Some(C::RDPID), 7, 0, Ecx, 22),
    b("cldemote", Some(C::CLDEMOTE), 7, 0, Ecx, 25),
    b("movdiri", Some(C::MOVDIRI), 7, 0, Ecx, 27),
    b("movdir64b", Some(C::MOVDIR64B), 7, 0, Ecx, 28),
    b("avx512_4vnniw", Some(C::AVX512_4VNNIW), 7, 0, Edx, 2),
    b("avx512_4fmaps", Some(C::AVX512_4FMAPS), 7, 0, Edx, 3),
    b("avx512_vp2intersect", Some(C::AVX512_VP2INTERSECT), 7, 0, Edx, 8),
    b("serialize", Some(C::SERIALIZE), 7, 0, Edx, 14),
    b("avx512_fp16", Some(C::AVX512_FP16), 7, 0, Edx, 23),
    b("sha512", Some(C::SHA512), 7, 1, Eax, 0),
    b("sm3", Some(C::SM3), 7, 1, Eax, 1),
    b("sm4", Some(C::SM4), 7, 1, Eax, 2),
    b("avx_vnni", Some(C::AVX_VNNI), 7, 1, Eax, 4),
    b("avx512_bf16", Some(C::AVX512_BF16), 7, 1, Eax, 5),
    b("avx_ifma", Some(C::AVX_IFMA), 7, 1, Eax, 23),
    b("avx_vnni_int8", Some(C::AVX_VNNI_INT8), 7, 1, Edx, 4),
    b("avx_ne_convert", Some(C::AVX_NE_CONVERT), 7, 1, Edx, 5),
    b("avx_vnni_int16", Some(C::AVX_VNNI_INT16), 7, 1, Edx, 10),
    b("xsaveopt", Some(C::XSAVEOPT), 0xd, 1, Eax, 0),
    b("xsavec", Some(C::XSAVEC), 0xd, 1, Eax, 1),
    b("xsaves", Some(C::XSAVES), 0xd, 1, Eax, 3),
    b("lzcnt", Some(C::LZCNT), EXT, 0, Ecx, 5),
    b("sse4a", Some(C::SSE4A), EXT, 0, Ecx, 6),
    b("prefetchw", Some(C::PREFETCHW), EXT, 0, Ecx, 8),
    b("xop", Some(C::XOP), EXT, 0, Ecx, 11),
    b("fma4", Some(C::FMA4), EXT, 0, Ecx, 16),
    b("tbm", Some(C::TBM), EXT, 0, Ecx, 21),
    b("rdtscp", Some(C::RDTSCP), EXT, 0, Edx, 27),
];

/// XCR0 bits (`xgetbv` with ecx = 0): the operating system saves the state.
const XCR0: &[(u32, &str)] = &[
    (1, "os_xmm"),
    (2, "os_ymm"),
    (5, "os_opmask"),
    (6, "os_zmm_hi256"),
    (7, "os_hi16_zmm"),
];
const XCR0_BASE: usize = 100;

const _: () = assert!(BITS.len() <= XCR0_BASE && XCR0_BASE + XCR0.len() < 127);

pub fn named(n: &str) -> Facts {
    if let Some(i) = BITS.iter().position(|x| x.name == n) {
        return 1 << i;
    }
    XCR0.iter()
        .position(|x| x.1 == n)
        .map_or(0, |i| 1 << (XCR0_BASE + i))
}

/// The fact of an instruction's CPUID feature; `None` when no known `cpuid`
/// bit proves it.
pub fn of(f: C) -> Option<Facts> {
    BITS.iter().position(|x| x.iced == Some(f)).map(|i| 1 << i)
}

/// Facts proven by bit `bit` of `reg` after `cpuid` with this leaf; `sub` is
/// `None` when ecx is not known.
pub fn cpuid_bit(leaf: u32, sub: Option<u32>, reg: Reg, bit: u32) -> Facts {
    let has_subleaves = matches!(leaf, 7 | 0xd);
    BITS.iter()
        .position(|x| {
            x.leaf == leaf && x.reg == reg && x.bit == bit && (!has_subleaves || sub == Some(x.sub))
        })
        .map_or(0, |i| 1 << i)
}

pub fn xcr0_bit(bit: u32) -> Facts {
    XCR0.iter()
        .position(|x| x.0 == bit)
        .map_or(0, |i| 1 << (XCR0_BASE + i))
}

fn xcr0_mask() -> Facts {
    ((1u128 << XCR0.len()) - 1) << XCR0_BASE
}

/// Only the CPU features of a set, without operating-system facts.
pub fn features(f: Facts) -> Facts {
    if impossible(f) {
        return 0;
    }
    f & !(xcr0_mask() | named("osxsave"))
}

/// What a feature implies: an instruction set that extends another one by
/// definition (Intel SDM vol. 1, ch. 5 and 14). Separate CPUID bits that only
/// happen to come together (avx2 and bmi2, sse4_2 and popcnt) are not here.
const IMPLIES: &[(&str, &[&str])] = &[
    ("sse2", &["sse"]),
    ("sse3", &["sse2"]),
    ("ssse3", &["sse3"]),
    ("sse4_1", &["ssse3"]),
    ("sse4_2", &["sse4_1"]),
    ("avx", &["sse4_2", "xsave"]),
    ("f16c", &["avx"]),
    ("fma", &["avx"]),
    ("avx2", &["avx"]),
    ("vaes", &["avx", "aes"]),
    ("vpclmulqdq", &["avx", "pclmulqdq"]),
    ("avx_vnni", &["avx2"]),
    ("avx_ifma", &["avx2"]),
    ("avx_vnni_int8", &["avx2"]),
    ("avx_vnni_int16", &["avx2"]),
    ("avx_ne_convert", &["avx2"]),
    ("avx512f", &["avx2"]),
    ("avx512dq", &["avx512f"]),
    ("avx512_ifma", &["avx512f"]),
    ("avx512pf", &["avx512f"]),
    ("avx512er", &["avx512f"]),
    ("avx512cd", &["avx512f"]),
    ("avx512bw", &["avx512f"]),
    ("avx512vl", &["avx512f"]),
    ("avx512_vbmi", &["avx512bw"]),
    ("avx512_vbmi2", &["avx512bw"]),
    ("avx512_vnni", &["avx512f"]),
    ("avx512_bitalg", &["avx512bw"]),
    ("avx512_vpopcntdq", &["avx512f"]),
    ("avx512_vp2intersect", &["avx512f"]),
    ("avx512_bf16", &["avx512bw"]),
    ("avx512_fp16", &["avx512bw"]),
    ("osxsave", &["xsave"]),
];

/// `f` with everything it implies.
pub fn closure(mut f: Facts) -> Facts {
    if impossible(f) {
        return f;
    }
    loop {
        let mut n = f;
        for (a, bs) in IMPLIES {
            if f & named(a) != 0 {
                for x in *bs {
                    n |= named(x);
                }
            }
        }
        if n == f {
            return f;
        }
        f = n;
    }
}

/// Names of a fact set, CPU features and operating-system facts.
pub fn names(f: Facts) -> Vec<String> {
    if impossible(f) {
        return Vec::new();
    }
    let cpu = BITS.iter().enumerate().map(|(i, x)| (i, x.name));
    let os = XCR0.iter().enumerate().map(|(i, x)| (XCR0_BASE + i, x.1));
    cpu.chain(os)
        .filter(|(i, _)| f >> i & 1 == 1)
        .map(|(_, n)| n.to_string())
        .collect()
}

/// Operating-system state an instruction needs: ymm registers, or the
/// AVX-512 state.
pub fn os_need(evex: bool) -> Facts {
    let ymm = named("os_xmm") | named("os_ymm");
    if evex {
        ymm | named("os_opmask") | named("os_zmm_hi256") | named("os_hi16_zmm")
    } else {
        ymm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpuid_bits_prove_the_documented_features() {
        for (leaf, sub, reg, bit, name) in [
            (1, 0, Ecx, 28, "avx"),
            (1, 0, Ecx, 12, "fma"),
            (7, 0, Ebx, 5, "avx2"),
            (7, 0, Ebx, 3, "bmi1"),
            (7, 0, Ebx, 16, "avx512f"),
            (7, 0, Ecx, 6, "avx512_vbmi2"),
            (7, 1, Eax, 4, "avx_vnni"),
            (EXT, 0, Ecx, 5, "lzcnt"),
        ] {
            assert_eq!(names(cpuid_bit(leaf, Some(sub), reg, bit)), [name]);
        }
        // Leaf 7 without a known subleaf proves nothing; leaf 1 has none.
        assert_eq!(cpuid_bit(7, None, Ebx, 5), 0);
        assert_ne!(cpuid_bit(1, None, Ecx, 28), 0);
    }

    #[test]
    fn names_agree_with_the_isa_table_and_are_unique() {
        for (i, x) in BITS.iter().enumerate() {
            if let Some(c) = x.iced {
                assert_eq!(crate::isa::display_name(c), x.name);
            }
            assert!(!BITS[..i].iter().any(|y| y.name == x.name
                || (y.leaf, y.sub, y.reg, y.bit) == (x.leaf, x.sub, x.reg, x.bit)));
        }
        for (a, bs) in IMPLIES {
            assert_ne!(named(a), 0, "{a}");
            for x in *bs {
                assert_ne!(named(x), 0, "{x}");
            }
        }
    }

    #[test]
    fn implications_are_transitive_and_not_generous() {
        let c = closure(named("avx512bw"));
        assert!(["avx512f", "avx2", "avx", "sse2"]
            .iter()
            .all(|n| c & named(n) != 0));
        let a = closure(named("avx2"));
        assert!(
            ["fma", "bmi1", "bmi2", "lzcnt", "f16c", "popcnt", "avx512f"]
                .iter()
                .all(|n| a & named(n) == 0)
        );
        assert_eq!(a & os_need(false), 0);
    }
}
