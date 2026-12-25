#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Generate the SWARog Rust intrinsic matrix sources.

Reads the stdarch sources shipped with a Rust toolchain (rust-src component),
extracts every `pub [unsafe] fn _xxx` with its #[target_feature] attribute and
writes, per compilation unit (family x oracle chip x chunk):

  <out>/<unit>.rs        no_std crate, one `#[no_mangle] extern "C" fn t_<name>() -> u64`
                         per intrinsic (hash of outputs over a few deterministic inputs)
  <out>/<unit>.drv.c     C driver: weak references to every t_ function
  <out>/manifest.tsv     unit, name, features, chip, status(gen|skip), reason
  <out>/gen-state.json   per-intrinsic attempt counters (immediate fallback)

Usage: gen.py --stdarch <.../core_arch/src> --out DIR [--arch x86_64|i686]
              [--chunk N] [--state FILE] [--drop name,...]
"""
import argparse, json, os, re, sys

# ---------------------------------------------------------------------------
# oracle chip per target feature (min chip that has it); order = rank
CHIP_RANK = ["p4", "mrm", "nhm", "wsm", "ivb", "hsw", "bdw", "skx", "cpx", "icx",
             "tgl", "spr", "adl", "srf", "glm"]
FEAT_CHIP = {
    "sse": "p4", "sse2": "p4", "fxsr": "p4", "sse3": "mrm", "ssse3": "mrm",
    "cmpxchg16b": "mrm",
    "sse4.1": "nhm", "sse4.2": "nhm", "popcnt": "nhm", "aes": "wsm", "pclmulqdq": "wsm",
    "avx": "ivb", "f16c": "ivb", "xsave": "ivb", "rdrand": "ivb",
    "avx2": "hsw", "fma": "hsw", "bmi1": "hsw", "bmi2": "hsw", "lzcnt": "hsw",
    "movbe": "hsw", "rtm": "hsw", "adx": "bdw", "rdseed": "bdw",
    "avx512f": "skx", "avx512bw": "skx", "avx512dq": "skx", "avx512cd": "skx",
    "avx512vl": "skx", "avx512bf16": "cpx",
    "avx512vbmi": "icx", "avx512vbmi2": "icx", "avx512vnni": "icx", "avx512bitalg": "icx",
    "avx512vpopcntdq": "icx", "avx512ifma": "icx", "gfni": "icx", "vaes": "icx",
    "vpclmulqdq": "icx", "avx512vp2intersect": "tgl", "avx512fp16": "spr",
    "avxvnni": "adl", "avxifma": "srf", "avxneconvert": "srf", "avxvnniint8": "srf",
    "sha": "glm", "clflushopt": "skl", "clwb": "icx",
}
CHIP_CPU = {  # LLVM -mcpu for the oracle build of the chip
    "p4": "x86-64", "mrm": "core2", "nhm": "nehalem", "wsm": "westmere", "ivb": "ivybridge",
    "hsw": "haswell", "bdw": "broadwell", "skx": "skylake-avx512", "cpx": "cooperlake",
    "icx": "icelake-server", "tgl": "tigerlake", "spr": "sapphirerapids", "adl": "alderlake",
    "srf": "sierraforest", "glm": "goldmont", "skl": "skylake",
}
NO_ORACLE = {"sse4a", "tbm", "xop"}  # AMD-only: SDE has no such chip

# ---------------------------------------------------------------------------
# intrinsics whose result is not a function of the inputs, or that cannot be run
SPECIAL_RE = re.compile(r"^_(rdrand\d*_step|rdseed\d*_step|xbegin|xend|xabort|xtest|rdtsc|__rdtscp|"
                        r"rdpid_u32|xgetbv|_xgetbv|__cpuid.*|__get_cpuid_max|cpuid_count|"
                        r"mm_clflush|mm_clflushopt|_mm_clwb|mm_clwb|clflushopt|clwb|"
                        r"__rdtscp|_mm_pause|ud2)$")
SPECIAL_FAMS = {"rdrand", "rtm", "cpuid", "rdtsc", "clflushopt", "cldemote", "movrs", "xsave", "fxsr"}
SKIP_RE = [
    (re.compile(r"undefined"), "result is undefined by definition"),
    (re.compile(r"^_mm(256|512)?_cast\w*(128|256)_\w*(256|512)$"), "upper bits undefined by definition"),
    (re.compile(r"^_mm_(monitor|mwait|setcsr|getcsr|cldemote|ptwrite)|^_MM_SET|^_MM_GET"), "privileged/system state"),
    (re.compile(r"^_(xsave|xrstor|xsaves|xrstors|fxsave|fxrstor|xsetbv|xgetbv|xsavec|xsaveopt)"), "saves machine state; output is machine dependent"),
    (re.compile(r"^_(loadiwkey|aes(enc|dec)(128|256)kl|aes(enc|dec)wide|encodekey|testui|stui|clui|senduipi|"
                r"tile|_tile|ldtilecfg|sttilecfg)"), "Key Locker/UINTR/AMX: no oracle chip state"),
    (re.compile(r"^_mm_(prefetch|clflush)$"), None),  # handled normally
]
SKIP_FILES = {"amx", "kl", "test", "macros", "mod", "cpuid_dummy", "uintr", "eflags", "bswap"}  # bswap kept below
SKIP_FILES.discard("bswap")

VEC_RE = re.compile(r"^__m(128|256|512)(bh|h|d|i)?$")
INTS = {"i8": 1, "i16": 2, "i32": 4, "i64": 8, "u8": 1, "u16": 2, "u32": 4, "u64": 8,
        "isize": 8, "usize": 8, "__mmask8": 1, "__mmask16": 2, "__mmask32": 4, "__mmask64": 8,
        "__mmask": 8}
MASK_T = {"__mmask8": "u8", "__mmask16": "u16", "__mmask32": "u32", "__mmask64": "u64"}

# ---------------------------------------------------------------------------
def split_top(s, sep=","):
    out, depth, cur = [], 0, ""
    for ch in s:
        if ch in "<([{": depth += 1
        elif ch in ">)]}": depth -= 1
        if ch == sep and depth == 0:
            out.append(cur); cur = ""
        else:
            cur += ch
    if cur.strip(): out.append(cur)
    return [x.strip() for x in out if x.strip()]

def match_close(s, i, o, c):
    d = 0
    while i < len(s):
        if s[i] == o: d += 1
        elif s[i] == c:
            d -= 1
            if d == 0: return i
        i += 1
    return -1

class Intr:
    pass

FN_RE = re.compile(r"^[ \t]*pub (?:const )?(unsafe )?fn (_[A-Za-z0-9_]+)", re.M)

def parse_file(path, x64):
    txt = open(path, encoding="utf-8").read()
    m = re.search(r"^#\[cfg\(test\)\]\s*\nmod tests", txt, re.M)
    if m: txt = txt[:m.start()]
    res = []
    prev_end = 0
    for mm in FN_RE.finditer(txt):
        # attribute segment: from previous top-level closing brace / semicolon line
        seg_start = max(txt.rfind("\n}\n", 0, mm.start()), txt.rfind("\n};\n", 0, mm.start()),
                        txt.rfind("\n}", 0, mm.start()) if False else -1)
        seg = txt[max(seg_start, 0):mm.start()]
        feats = []
        for f in re.findall(r'target_feature\(\s*enable\s*=\s*"([^"]+)"', seg):
            feats += [x.strip() for x in f.split(",")]
        i = mm.end()
        # optional generics
        while txt[i].isspace(): i += 1
        consts = []
        if txt[i] == "<":
            j = match_close(txt, i, "<", ">")
            for g in split_top(txt[i + 1:j]):
                cm = re.match(r"const\s+(\w+)\s*:\s*(\w+)", g)
                if cm: consts.append((cm.group(1), cm.group(2)))
                else: consts.append((g, "?"))
            i = j + 1
        while txt[i].isspace(): i += 1
        assert txt[i] == "(", (path, mm.group(2))
        j = match_close(txt, i, "(", ")")
        params = []
        for p in split_top(txt[i + 1:j]):
            pm = re.match(r"(?:mut\s+)?(\w+)\s*:\s*(.+)$", p, re.S)
            params.append((pm.group(1), re.sub(r"\s+", " ", pm.group(2)).strip()))
        k = txt.index("{", j)
        hdr = txt[j + 1:k]
        ret = None
        rm = re.search(r"->\s*(.+?)\s*(where.*)?$", hdr, re.S)
        if rm: ret = re.sub(r"\s+", " ", rm.group(1)).strip()
        # body (to the closing brace at col 0 or end)
        e = txt.find("\n}\n", k)
        body = txt[k:e if e > 0 else len(txt)]
        it = Intr()
        it.name = mm.group(2); it.unsafe = bool(mm.group(1)); it.feats = feats
        it.consts = consts; it.params = params; it.ret = ret; it.body = body
        it.file = os.path.basename(path)[:-3]; it.x64 = x64
        it.cfg = re.findall(r"#\[cfg\(([^\n]*)\)\]", seg)
        res.append(it)
    return res

def const_values(it, attempt):
    """Candidate values per const generic param (list of literals)."""
    out = []
    for (cn, ct) in it.consts:
        vals = None
        if re.search(r"static_assert_rounding!\(\s*%s\s*\)" % cn, it.body):
            vals = [4, 8, 11]
        elif re.search(r"static_assert_mantissas_sae!\(\s*%s\s*\)" % cn, it.body):
            vals = [4, 8, 12]
        elif re.search(r"static_assert_sae!\(\s*%s\s*\)" % cn, it.body):
            vals = [4, 8]
        elif re.search(r"static_assert_imm8_scale!\(\s*%s\s*\)" % cn, it.body) or cn == "SCALE":
            vals = [1, 4, 8]
        else:
            m = re.search(r"static_assert_uimm_bits!\(\s*%s\s*,\s*(\d+)\s*\)" % cn, it.body)
            if m:
                b = int(m.group(1)); mx = (1 << b) - 1
                vals = [0, mx, (0x59 & mx) or 1]
            else:
                m = re.search(r"static_assert_simm_bits!\(\s*%s\s*,\s*(\d+)\s*\)" % cn, it.body)
                if m:
                    b = int(m.group(1)); vals = [0, (1 << (b - 1)) - 1, -(1 << (b - 1))]
        if vals is None:
            vals = [[0, 1, 2], [1, 2, 3], [4, 8, 11], [3, 7, 15], [255, 127, 31]][min(attempt, 4)]
        out.append(vals)
    return out

def chip_of(feats):
    best = None
    for f in feats:
        c = FEAT_CHIP.get(f)
        if c is None: continue
        if best is None or CHIP_RANK.index(c) > CHIP_RANK.index(best) or (c == "skl"):
            best = c if c != "skl" else best or c
    return best or "p4"

def rust_ty_kind(t):
    if VEC_RE.match(t):
        return "vecf" if t.endswith(("__m128", "__m256", "__m512", "d")) and not t.endswith("bh") else "veci"
    return None

# gather / scatter index detection
def index_width(name):
    m = re.search(r"i(32|64)(lo)?(ext)?(gather|scatter)", name)
    if not m: return None
    return 32 if (m.group(1) == "32") else 64

IDX_PARAM = {"vindex", "offsets", "index", "base_addr_offsets", "idx_unused"}

def gen_args(it, variant, consts_lit):
    """returns (setup_lines, arg_exprs, post_hash_exprs, skip_reason)"""
    setup, args, post = [], [], []
    iw = index_width(it.name)
    for pi, (pn, pt) in enumerate(it.params):
        s = f"S ^ {pi * 0x9E37 + 1}u64"
        if iw and pn in IDX_PARAM and VEC_RE.match(pt):
            setup.append(f"let a{pi}: {pt} = idx::<{pt}, {iw}>();")
            args.append(f"a{pi}")
            continue
        if VEC_RE.match(pt):
            kind = "1" if (pt.endswith(("__m128", "__m256", "__m512", "d"))) else "0"
            setup.append(f"let a{pi}: {pt} = core::hint::black_box(gv::<{pt}>({s}, V, {kind}));")
            args.append(f"a{pi}")
        elif pt in MASK_T or pt in INTS:
            t = MASK_T.get(pt, pt)
            setup.append(f"let a{pi}: {t} = core::hint::black_box(gi::<{t}>({s}, V));")
            args.append(f"a{pi}")
        elif pt in ("f32", "f64"):
            setup.append(f"let a{pi}: {pt} = core::hint::black_box(gf::<{pt}>({s}, V));")
            args.append(f"a{pi}")
        elif pt == "bool":
            setup.append(f"let a{pi}: bool = core::hint::black_box(V & 1 == 1);")
            args.append(f"a{pi}")
        elif pt.startswith("*const") or pt.startswith("*mut"):
            inner = pt.split(None, 1)[1] if pt.startswith("*mut") or pt.startswith("*const") else pt
            inner = re.sub(r"^(const|mut)\s+", "", pt)
            args.append(f"(core::hint::black_box(buf.0.as_mut_ptr()) as {pt})")
        elif pt.startswith("&mut "):
            inner = pt[5:].strip()
            if VEC_RE.match(inner):
                setup.append(f"let mut a{pi}: {inner} = gv::<{inner}>({s}, V, 0);")
            else:
                setup.append(f"let mut a{pi}: {MASK_T.get(inner, inner)} = gi::<{MASK_T.get(inner, inner)}>({s}, V);")
            args.append(f"&mut a{pi}")
            post.append(f"a{pi}")
        elif pt.startswith("&"):
            return None, None, None, f"unsupported parameter type {pt}"
        else:
            return None, None, None, f"unsupported parameter type {pt}"
    return setup, args, post, None

def gen_fn(it, attempt, nvar):
    vals = const_values(it, attempt)
    body = []
    feats = ",".join(it.feats)
    for v in range(nvar):
        lit = []
        for (cn, ct), vl in zip(it.consts, vals):
            x = vl[v % len(vl)]
            lit.append(str(x))
        setup, args, post, why = gen_args(it, v, lit)
        if why: return None, why
        turbo = ("::<" + ",".join(lit) + ">") if lit else ""
        rt = it.ret
        block = [f"    {{ let V: u64 = {v}; let S: u64 = 0x1234_5678_9abc_def0u64.wrapping_add({v}u64 * 0x9e37_79b9);",
                 "      let mut buf = Buf::new(S);"]
        block += ["      " + l for l in setup]
        call = f"{it.name}{turbo}({', '.join(args)})"
        if rt is None or rt == "()":
            block.append(f"      {call};")
        else:
            block.append(f"      let r = {call}; hb(&mut h, &r);")
        for p in post:
            block.append(f"      hb(&mut h, &{p});")
        block.append("      hb(&mut h, &buf.0); }")
        body += block
    tf = f'#[target_feature(enable = "{feats}")]\n' if feats else ""
    src = (tf + f'#[inline(never)]\n#[no_mangle]\n'
           f'#[allow(unused_variables, unused_mut, non_snake_case, unused_unsafe)]\n'
           f'pub unsafe extern "C" fn t_{it.name}() -> u64 {{\n'
           f"    let mut h: u64 = 0xcbf29ce484222325;\n" + "\n".join(body) + "\n    h\n}\n")
    return src, None

PRELUDE = r'''// generated by plugins/swarog/rust-matrix/gen.py -- do not edit
#![no_std]
#![allow(unused_imports, dead_code, unused_unsafe, non_snake_case)]
#![allow(unknown_lints, unnecessary_transmutes, static_mut_refs)]
__FEATURES__
#[cfg(target_arch = "x86")] use core::arch::x86::*;
#[cfg(target_arch = "x86_64")] use core::arch::x86_64::*;
use core::mem::size_of;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { loop {} }

#[repr(C, align(64))]
struct Buf([u8; 1024]);
impl Buf {
    #[inline(always)]
    fn new(s: u64) -> Buf {
        let mut b = Buf([0; 1024]);
        let mut x = s | 1;
        let mut i = 0;
        while i < 1024 { x = nx(x); b.0[i] = (x >> 29) as u8; i += 1; }
        b
    }
}

#[inline(always)]
fn nx(mut x: u64) -> u64 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x }

#[inline(always)]
fn hb<T>(h: &mut u64, v: &T) {
    let p = v as *const T as *const u8;
    let n = size_of::<T>();
    let mut i = 0;
    while i < n {
        let b = unsafe { core::ptr::read_volatile(p.add(i)) } as u64;
        *h = (*h ^ b).wrapping_mul(0x100000001b3);
        i += 1;
    }
}

// edge-case float bit patterns (f64 / f32), chosen per lane
const F64E: [u64; 16] = [0x0, 0x8000000000000000, 0x3ff0000000000000, 0xbff8000000000000,
    0x7ff0000000000000, 0xfff0000000000000, 0x7ff8000000000000, 0x4059000000000000,
    0x0010000000000000, 0x000fffffffffffff, 0x7fefffffffffffff, 0xc00921fb54442d18,
    0x3fe0000000000000, 0x41dfffffffc00000, 0xc1e0000000000000, 0x4330000000000000];
const F32E: [u32; 16] = [0x0, 0x80000000, 0x3f800000, 0xbfc00000, 0x7f800000, 0xff800000,
    0x7fc00000, 0x42c80000, 0x00800000, 0x007fffff, 0x7f7fffff, 0xc0490fdb, 0x3f000000,
    0x4effffff, 0xcf000000, 0x4b000000];

// vector generator. kind: 0 integer bits, 1 float lanes.
// V=0: random normal-ish; V=1: edge values / patterns; V=2: random bits
#[inline(always)]
unsafe fn gv<T: Copy>(s: u64, v: u64, kind: u64) -> T {
    let mut w = [0u64; 8];
    let mut x = s | 1;
    let mut i = 0;
    while i < 8 { x = nx(x); w[i] = x.wrapping_mul(0x2545F4914F6CDD1D); i += 1; }
    if v == 1 {
        i = 0;
        while i < 8 {
            let r = w[i];
            if kind == 1 {
                let lo = F32E[(r & 15) as usize] as u64;
                let hi = F32E[((r >> 8) & 15) as usize] as u64;
                // alternate: pair of f32 edge values, or one f64 edge value
                w[i] = if (r >> 20) & 1 == 0 { lo | (hi << 32) } else { F64E[((r >> 4) & 15) as usize] };
            } else {
                w[i] = match (r >> 59) & 7 {
                    0 => 0, 1 => !0u64, 2 => 0x8000000080008080, 3 => 0x7f7f7fff7fff7fff,
                    4 => 0x0101010101010101 * (r & 0xff), 5 => r & 0x00ff00ff00ff00ff,
                    6 => 0x8000000000000000, _ => r };
            }
            i += 1;
        }
    } else if v == 0 && kind == 1 {
        // normal-range floats: keep exponent moderate (both f32 pair and f64 interpretations stay finite)
        i = 0;
        while i < 8 {
            let r = w[i];
            let a = (((r >> 40) as u32 & 0x007fffff) | 0x3f800000 | (((r >> 20) as u32 & 3) << 24)) ^ (((r >> 62) as u32) << 31);
            let b = (((r >> 8) as u32 & 0x007fffff) | 0x3f800000 | (((r >> 10) as u32 & 3) << 24)) ^ (((r >> 63) as u32) << 31);
            w[i] = (a as u64) | ((b as u64) << 32);
            i += 1;
        }
    }
    core::ptr::read_unaligned(w.as_ptr() as *const T)
}

// small non-negative indices: lane i -> (i * 3 + 1) % 14, lane width W bits
#[inline(always)]
unsafe fn idx<T: Copy, const W: usize>() -> T {
    let mut w = [0u64; 8];
    let n = size_of::<T>() * 8 / W;
    let mut i = 0;
    while i < n {
        let val = ((i * 3 + 1) % 14) as u64;
        if W == 32 { w[i / 2] |= val << (32 * (i % 2)); } else { w[i] = val; }
        i += 1;
    }
    core::ptr::read_unaligned(w.as_ptr() as *const T)
}

trait FromU64 { fn f(x: u64) -> Self; fn edge(i: usize) -> Self; }
macro_rules! impl_fu { ($($t:ty),*) => { $(impl FromU64 for $t {
    #[inline(always)] fn f(x: u64) -> Self { x as $t }
    #[inline(always)] fn edge(i: usize) -> Self {
        match i % 6 { 0 => 0, 1 => !0, 2 => (!0 as $t) >> 1, 3 => ((!0 as $t) >> 1).wrapping_add(1), 4 => 1, _ => 0x55 as $t } } })* } }
impl_fu!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

#[inline(always)]
fn gi<T: FromU64>(s: u64, v: u64) -> T {
    let r = nx(nx(s | 1)).wrapping_mul(0x2545F4914F6CDD1D);
    if v == 0 { T::f(r) } else if v == 1 { T::edge((r >> 40) as usize) } else { T::f(r >> 3) }
}
trait FromF { fn g(s: u64, v: u64) -> Self; }
impl FromF for f32 { #[inline(always)] fn g(s: u64, v: u64) -> f32 { let r = nx(s | 1); if v == 1 { f32::from_bits(F32E[(r & 15) as usize]) } else if v == 0 { f32::from_bits(((r as u32) & 0x007fffff) | 0x40000000) } else { f32::from_bits(r as u32) } } }
impl FromF for f64 { #[inline(always)] fn g(s: u64, v: u64) -> f64 { let r = nx(s | 1); if v == 1 { f64::from_bits(F64E[(r & 15) as usize]) } else if v == 0 { f64::from_bits((r & 0x000fffffffffffff) | 0x4000000000000000) } else { f64::from_bits(r) } } }
#[inline(always)]
fn gf<T: FromF>(s: u64, v: u64) -> T { T::g(s, v) }

'''

DRV = r'''// generated driver: calls every t_ function that is present in the object.
// argv[1] = first index to run (default 0); argv[2] = last index (default all).
/* no libc headers: the host has no 32-bit development files */
long write(int, const void *, unsigned long);
static unsigned long slen(const char *s) { unsigned long n = 0; while (s[n]) n++; return n; }
static int seq(const char *a, const char *b) { while (*a && *a == *b) { a++; b++; } return *a == *b; }
static int ato(const char *s) { int v = 0; while (*s >= '0' && *s <= '9') v = v * 10 + (*s++ - '0'); return v; }
%(decls)s
typedef unsigned long long (*fn_t)(void);
static const struct { const char *n; fn_t f; } T[] = {
%(tab)s
};
static void emit(const char *n, unsigned long long h) {
  char b[160]; int k = 0; const char *x = "0123456789abcdef";
  for (const char *p = n; *p && k < 120; p++) b[k++] = *p;
  b[k++] = ' ';
  for (int i = 60; i >= 0; i -= 4) b[k++] = x[(h >> i) & 15];
  b[k++] = '\n';
  write(1, b, k);
}
int main(int argc, char **argv) {
  unsigned n = sizeof T / sizeof T[0], a = 0, z = n;
  if (argc > 1) a = (unsigned)ato(argv[1]);
  if (argc > 2) z = (unsigned)ato(argv[2]);
  if (argc > 1 && seq(argv[1], "list")) { for (unsigned i = 0; i < n; i++) if (T[i].f) { write(1, T[i].n, slen(T[i].n)); write(1, "\n", 1);} return 0; }
  for (unsigned i = a; i < n && i < z; i++) {
    if (!T[i].f) continue;
    char s[24]; int k = 0; unsigned v = i; char r[12]; int m = 0;
    do { r[m++] = '0' + v %% 10; v /= 10; } while (v);
    while (m) s[k++] = r[--m];
    s[k++] = ' '; write(2, s, k); write(2, T[i].n, slen(T[i].n)); write(2, "\n", 1);
    emit(T[i].n, T[i].f());
  }
  return 0;
}
'''

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stdarch", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--arch", default="x86_64")
    ap.add_argument("--chunk", type=int, default=300)
    ap.add_argument("--state", default=None)
    ap.add_argument("--nvar", type=int, default=3)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    state = {}
    sp = a.state or os.path.join(a.out, "gen-state.json")
    if os.path.exists(sp): state = json.load(open(sp))
    attempts = state.get("attempts", {}); dropped = set(state.get("dropped", []))
    intr = []
    for sub, x64 in (("x86", False), ("x86_64", True)):
        if x64 and a.arch != "x86_64": continue
        d = os.path.join(a.stdarch, sub)
        if not os.path.isdir(d): continue
        for fn in sorted(os.listdir(d)):
            if not fn.endswith(".rs"): continue
            stem = fn[:-3]
            if stem in SKIP_FILES or stem == "mod": continue
            intr += parse_file(os.path.join(d, fn), x64)
    # features gates
    gates = set(re.findall(r'unstable\(\s*feature\s*=\s*"([a-z0-9_]+)"', "".join(
        open(os.path.join(a.stdarch, s, f), encoding="utf-8").read()
        for s in ("x86", "x86_64") if os.path.isdir(os.path.join(a.stdarch, s))
        for f in os.listdir(os.path.join(a.stdarch, s)) if f.endswith(".rs"))))
    rows = []   # manifest
    units = {}
    seen = set()
    for it in intr:
        if it.name in seen: continue
        seen.add(it.name)
        fam = it.file
        reason = None
        for rx, why in SKIP_RE:
            if why and rx.search(it.name): reason = reason or why
        if it.name in dropped: reason = reason or "rustc rejected every immediate tried (generator limitation)"
        if any("f16" in p[1] for p in it.params) or (it.ret and "f16" in it.ret and "__m" not in it.ret):
            reason = reason or "f16 scalar type"
        if fam == "bt": reason = reason or "bit offset is unbounded relative to the test buffer (generator limitation)"
        if it.name.endswith("_mm_getcsr"): reason = reason or "system state"
        special = fam in SPECIAL_FAMS or bool(SPECIAL_RE.match(it.name))
        if it.name in ("_xend",): reason = "XEND outside a transaction faults (#GP)"
        if "x86_64" in "".join(it.cfg) and a.arch != "x86_64": reason = reason or "cfg x86_64"
        if it.x64 and a.arch != "x86_64": reason = reason or "x86_64-only"
        chip = chip_of(it.feats) if it.feats else "p4"
        if set(it.feats) & NO_ORACLE: chip = "none"
        if special: chip = "special"
        if reason:
            rows.append((fam, "-", it.name, ",".join(it.feats), chip, "skip", reason)); continue
        src, why = gen_fn(it, attempts.get(it.name, 0), a.nvar)
        if why:
            rows.append((fam, "-", it.name, ",".join(it.feats), chip, "skip", why)); continue
        units.setdefault((fam, chip), []).append((it, src))
    # chunk and write
    names = []
    for (fam, chip), lst in sorted(units.items()):
        for ci in range(0, len(lst), a.chunk):
            part = lst[ci:ci + a.chunk]
            uname = f"{fam}.{chip}" + (f".{ci // a.chunk}" if len(lst) > a.chunk else "")
            fe = ",".join(sorted(gates | {"stdarch_x86_avx512", "avx512_target_feature",
                                           "sse4a_target_feature", "tbm_target_feature", "adx_target_feature",
                                           "movbe_target_feature", "rtm_target_feature"}))
            pre = PRELUDE.replace("__FEATURES__", "#![feature(%s)]" % fe)
            open(os.path.join(a.out, uname + ".rs"), "w").write(pre + "\n".join(s for _, s in part))
            tn = [it.name for it, _ in part]
            decls = "\n".join(f"extern unsigned long long t_{n}(void) __attribute__((weak));" for n in tn)
            tab = ",\n".join(f'  {{"{n}", t_{n}}}' for n in tn)
            open(os.path.join(a.out, uname + ".drv.c"), "w").write(DRV % {"decls": decls, "tab": tab})
            for it, _ in part:
                rows.append((fam, uname, it.name, ",".join(it.feats), chip, "gen", ""))
            names.append(uname)
    with open(os.path.join(a.out, "manifest.tsv"), "w") as f:
        f.write("family\tunit\tintrinsic\tfeatures\tchip\tgen\treason\n")
        for r in rows: f.write("\t".join(r) + "\n")
    open(os.path.join(a.out, "units.txt"), "w").write("\n".join(names) + "\n")
    json.dump({"attempts": attempts, "dropped": sorted(dropped)}, open(sp, "w"), indent=1)
    print("units:", len(names), "intrinsics generated:", sum(1 for r in rows if r[5] == "gen"),
          "skipped:", sum(1 for r in rows if r[5] == "skip"))

if __name__ == "__main__":
    main()
