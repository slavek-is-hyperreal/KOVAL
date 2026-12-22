#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Generate, build and run one test per C intrinsic: the lowered program against native results.

  gentest.py run --llvm 18 --plugin <so> --work DIR --rung core2[,...] [--sde sde64]
                 [--only REGEX] [--states FILE] [--result FILE] [--known FILE] [-- OPT-OPTIONS]

The reference of an intrinsic is the same wrapper compiled without the pass for the features it
needs, run on the host if it has them, else under Intel SDE; it is built at -O2 and -O0, and an
intrinsic whose two references differ is reported as "oracle unstable". The lowered program is built
by clang with the pass plugin for the rung and run under SDE as the rung's chip (or natively with
--native-rung when the host can). Without SDE, what the host cannot run is skipped and said so.
"""
import argparse
import concurrent.futures
import json
import os
import re
import resource
import shutil
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402
import states as st  # noqa: E402

TESTDIR = os.path.join(common.ROOT, "test")

# ---- what is not tested, by class -------------------------------------------------------------
UNSUPPORTED = [
    ("gather/scatter: the index vector is an address, random values would fault",
     r"gather|scatter"),
    ("AMX tiles: state set up by tile configuration", r"tile|_tdp|_tcmm|_tcvt|_tmul|amx"),
    ("Key Locker: machine-specific wrapping keys", r"_loadiwkey|_encodekey|_mm_aes\w*kl|_mm_aes\w*wide"),
    ("MXCSR read or write: state, not a value", r"_mm_getcsr|_mm_setcsr|_mm_ldmxcsr|_mm_stmxcsr|_MM_"),
    ("system, random or time: the result is not a function of the operands",
     r"rdrand|rdseed|rdtsc|rdpmc|rdpid|rdpru|_cpuid|__cpuid|xgetbv|xsetbv|xsave|xrstor|fxsave|fxrstor|"
     r"fsbase|gsbase|rdpkru|wrpkru|msr|monitor|mwait|umonitor|umwait|tpause|enqcmd|serialize|hreset|invpcid|"
     r"_incssp|_rdssp|_saveprevssp|_rstorssp|_wrss|_wruss|_setssbsy|_clrssbsy|_xbegin|_xend|_xabort|_xtest|"
     r"clui|stui|testui|senduipi|__llwpcb|__slwpcb|__lwp|ptwrite|clzero|wbinvd|wbnoinvd|readflags|writeflags|"
     r"__readeflags|_encl|_pconfig|susldtrk|resldtrk|__writeeflags|__halt|__nop|__debugbreak|__int2c|__readcr|__readdr|__writecr|"
     r"__inbyte|__inword|__indword|__outbyte|__outword|__outdword|__ud2|_AddressOfReturnAddress|_ReturnAddress|"
     r"__readfs|__readgs|__writegs|__addgs|__incgs|__movs|__stos|_ReadBarrier|_WriteBarrier|_ReadWriteBarrier|"
     r"__faststorefence|_InterlockedE|_enable|_disable|__lidt|__sidt|__vm|_invpcid|_ptwrite|cldemote"),
    ("cache hints and fences: no observable result",
     r"prefetch|clflush|clwb|_mm_[lms]?fence|_mm_pause|_urdmsr|_uwrmsr|_mm_empty|_m_empty|_mm_stream_load$"),
    ("bit index used as an address: random indices would fault", r"_bittest|_interlockedbittest"),
    ("memory management, not an instruction", r"_mm_malloc|_mm_free"),
    ("value undefined by definition", r"_undefined"),
]
# Bytes of the result that the intrinsic defines; the rest is undefined by its definition.
UPPER_UNDEFINED = [
    (16, r"_mm256_cast(ps|pd|si|ph|bf16)128_\w*(ps|pd|si|ph|bf16)256$"),
    (16, r"_mm512_cast(ps|pd|si|ph|bf16)128_\w*(ps|pd|si|ph|bf16)512$"),
    (32, r"_mm512_cast(ps|pd|si|ph|bf16)256_\w*(ps|pd|si|ph|bf16)512$"),
    (16, r"_mm256_castsi128_si256$"), (16, r"_mm512_castsi128_si512$"), (32, r"_mm512_castsi256_si512$"),
]
# BSF and BSR of zero leave the destination undefined (Intel SDM, BSF/BSR).
ZERO_UNDEFINED = r"^(_bit_scan_forward|_bit_scan_reverse|__bsfd|__bsfq|__bsrd|__bsrq)$"


def unsupported_class(name, entry):
    for why, pat in UNSUPPORTED:
        if re.search(pat, name):
            return why
    if not entry.get("void") and not entry["params"]:
        return None
    if entry.get("void") and not any(p["kind"] == "ptr" for p in entry["params"]):
        return "no result and no memory operand"
    return None


def valid_bytes(name):
    for n, pat in UPPER_UNDEFINED:
        if re.match(pat, name):
            return n
    return 64


# ---- operands ------------------------------------------------------------------------------------
def operand_class(t):
    base = t.replace("const ", "").strip()
    if base.endswith("*"):
        return "C_PTR", 0
    m = re.match(r"__m(64|128|256|512)(d|i|h|bh|_u|i_u|d_u|h_u)?$", base)
    if m:
        n = int(m.group(1)) // 8
        kind = {"d": "C_F64", "d_u": "C_F64", "i": "C_INT", "i_u": "C_INT", "h": "C_F16", "h_u": "C_F16",
                "bh": "C_BF16"}.get(m.group(2), "C_F32" if n > 8 else "C_INT")
        return kind, n
    if base == "float":
        return "C_F32", 4
    if base == "double":
        return "C_F64", 8
    if base in ("_Float16", "__fp16"):
        return "C_F16", 2
    if base == "__bfloat16":
        return "C_BF16", 2
    for pat, n in ((r"char|__mmask8|__int8", 1), (r"short|__mmask16", 2), (r"long long|__int64|__mmask64", 8),
                   (r"__int128", 16), (r"long", 4), (r"int|__mmask32|unsigned|_MM\w+", 4)):
        if re.search(pat, base):
            return "C_INT", n
    return "C_INT", 8


# ---- sources -------------------------------------------------------------------------------------
def source(cat, names, excluded, bits):
    """C source of the tests of `names`; excluded: {(name, variant)} left out of this program."""
    out = [common.PRELUDE, '#include "gen_runtime.h"']
    rows = []
    for i, n in enumerate(names):
        e = cat[n]
        imms = e.get("imms", [[]])
        fns = []
        for v, combo in enumerate(imms):
            if (n, v) in excluded:
                fns.append("0")
                continue
            sym = "t%d_%d" % (i, v)
            out.append(common.wrapper(sym, e, combo))
            fns.append(sym)
        out.append("static const fn_t f%d[] = {%s};" % (i, ",".join(fns)))
        cls = [operand_class(p["type"]) if p["kind"] != "imm" else ("C_NONE", 0) for p in e["params"]]
        cls = cls[:6] + [("C_NONE", 0)] * (6 - len(cls))
        usesmem = any(c == "C_PTR" for c, _ in cls)
        fpenv = 1 if any(c in ("C_F32", "C_F64", "C_F16", "C_BF16") for c, _ in cls) or \
            re.search(r"_(ps|pd|ph|ss|sd|sh|pbh)($|_)|cvt", n) else 0
        rows.append('{"%s", %d, {%s}, {%s}, %d, f%d, 0, %d, %d, %d, %d, %d}' % (
            n, len(e["params"]), ",".join(c for c, _ in cls), ",".join(str(b) for _, b in cls), len(imms), i,
            len(imms[0]), valid_bytes(n), 1 if re.match(ZERO_UNDEFINED, n) else 0, 1 if usesmem else 0, fpenv))
    out.append("static const struct test tests[] = {\n%s\n};" % ",\n".join(rows))
    out.append("int main(int argc, char **argv) { return drive(tests, %d, argc, argv); }" % len(rows))
    return "\n".join(out) + "\n"


# The runtime skips a variant whose function is null.
CHUNK_FUNCTIONS = 1200


def chunks(cat, names):
    out, cur, size = [], [], 0
    for n in names:
        k = len(cat[n].get("imms", [[]]))
        if cur and (size + k > CHUNK_FUNCTIONS or len(cur) >= 150):
            out.append(cur)
            cur, size = [], 0
        cur.append(n)
        size += k
    if cur:
        out.append(cur)
    return out


# ---- building ------------------------------------------------------------------------------------
class Build:
    def __init__(self, args, tools, cat):
        self.a, self.tools, self.cat = args, tools, cat
        self.clang = tools["clang"]

    def compile(self, work, tag, names, rung, opt, excluded):
        """(binary or None, {(name, variant): reason} refused). rung None: the reference build."""
        bits = st.RUNGS[rung][1] if rung else 64
        excluded = dict(excluded)
        src = os.path.join(work, tag + ".c")
        out = os.path.join(work, tag + ".bin")
        for _ in range(200):
            with open(src, "w") as f:
                f.write(source(self.cat, names, excluded, bits))
            cmd = [self.clang, "-O%d" % opt, *common.FRONT, "-I", common.HERE, src]
            env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
            if bits == 32:
                cmd += common.M32
            if rung:
                env["SWAROG_TARGET_CPU"] = st.RUNGS[rung][0]
                if self.a.options:
                    cmd += ["-Xclang", "-load", "-Xclang", self.a.plugin]
                    for o in self.a.options:
                        cmd += ["-mllvm", o]
                cmd.append("-fpass-plugin=" + self.a.plugin)
            obj = src[:-2] + ".o"
            r = common.run(cmd + ["-c", "-o", obj], env=env)
            if not r.returncode:
                r = self.link(obj, out, bits)
                if not r.returncode:
                    return out, excluded
                sys.exit("link %s: %s" % (tag, r.stderr[:2000]))
            bad = {}
            for m in re.finditer(r"cannot lower (\S+) in function t(\d+)_(\d+).*?: (.*) \(target [\w.-]+\)", r.stderr):
                bad[(names[int(m.group(2))], int(m.group(3)))] = "%s: %s" % (m.group(1), m.group(4))
            for m in re.finditer(r"[Ii]n function:? '?@?t(\d+)_(\d+)", r.stderr):
                bad.setdefault((names[int(m.group(1))], int(m.group(2))), "llc cannot compile the lowered code")
            if not bad:
                lines, _ = common.errors_by_line(r.stderr, tag + ".c")
                text = open(src).read().split("\n")
                for line, msgs in lines.items():
                    m = re.search(r"void t(\d+)_(\d+)\(", text[line - 1])
                    if m:
                        bad[(names[int(m.group(1))], int(m.group(2)))] = msgs[0]
            if not bad:
                sys.exit("build %s: %s" % (tag, r.stderr[-3000:]))
            excluded.update(bad)
        sys.exit("build %s does not converge" % tag)

    def link(self, obj, out, bits):
        if bits == 64:
            return common.run([self.clang, obj, "-o", out, "-lm"])
        start = obj + ".start.o"
        r = common.run([self.clang, "-m32", "-c", os.path.join(TESTDIR, "start32.s"), "-o", start])
        if r.returncode:
            return r
        return common.run(["ld", "-m", "elf_i386", "-dynamic-linker", "/lib32/ld-linux.so.2", obj, start,
                           *LIB32, "-o", out])


LIB32 = ["/usr/lib32/libc.so.6", "/usr/lib32/libm.so.6", "/usr/lib32/libgcc_s.so.1"]


def have_lib32():
    return all(os.path.exists(p) for p in LIB32 + ["/lib32/ld-linux.so.2"]) and shutil.which("ld") is not None


# ---- running -------------------------------------------------------------------------------------
def host_features():
    try:
        with open("/proc/cpuinfo") as f:
            for line in f:
                if line.startswith("flags"):
                    flags = set(line.split(":")[1].split())
                    break
            else:
                return set()
    except OSError:
        return set()
    names = {"sse4_1": "sse4.1", "sse4_2": "sse4.2", "pclmulqdq": "pclmul", "pni": "sse3", "rdrand": "rdrnd",
             "sha_ni": "sha", "bmi1": "bmi", "avx512_vbmi2": "avx512vbmi2", "avx512_vnni": "avx512vnni",
             "avx512_bitalg": "avx512bitalg", "avx512_vpopcntdq": "avx512vpopcntdq"}
    return {names.get(f, f) for f in flags}


def unlimit_as():
    hard = resource.getrlimit(resource.RLIMIT_AS)[1]
    resource.setrlimit(resource.RLIMIT_AS, (hard, hard))


class Runner:
    def __init__(self, sde):
        self.sde = sde

    def run(self, cmd_args, chip, bits, timeout=600):
        """Output of the program: natively (chip None) under the memory limit, else under SDE."""
        if chip is None:
            cmd, pre = cmd_args, None
        else:
            exe = self.sde if bits == 64 else re.sub(r"64$", "", self.sde)
            cmd, pre = [exe, "-" + chip, "--", *cmd_args], unlimit_as
        try:
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, preexec_fn=pre)
            return r.stdout, r.returncode, r.stderr[-500:]
        except subprocess.TimeoutExpired as e:
            return (e.stdout or b"").decode(errors="replace"), -1, "timeout"

    def results(self, binary, chip, bits, names):
        """{(name, variant, mxcsr mode): hash} and {name: why it did not finish}; restarts after a crash."""
        hashes, broken, first = {}, {}, 0
        while first < len(names):
            out, rc, err = self.run([binary, str(first)], chip, bits)
            last, ended = None, False
            for line in out.split("\n"):
                w = line.split()
                if len(w) == 5 and w[0] == "R":
                    hashes[(w[1], int(w[2]), int(w[3]))] = w[4]
                elif len(w) == 3 and w[0] == "B":
                    last = int(w[1])
                elif w == ["END"]:
                    ended = True
            if ended:
                break
            if last is None:
                sys.exit("%s produced nothing under %s: rc %s %s" % (binary, chip, rc, err))
            broken[names[last]] = "crash or timeout (rc %s) %s" % (rc, err.strip().split("\n")[-1][:120])
            first = last + 1
        return hashes, broken


# The SDE chip of each rung, and reference chips by what the intrinsic needs.
RUNG_CHIP = {"pentium-m-m32": "p4", "x86-64": "p4p", "core2": "mrm", "penryn": "pnr", "nehalem": "nhm",
             "westmere": "wsm", "sandybridge": "snb", "ivybridge": "ivb", "haswell": "hsw", "broadwell": "bdw",
             "skylake": "skl", "skylake-avx512": "skx", "icelake-server": "icx", "alderlake": "adl",
             "sapphirerapids": "spr", "graniterapids": "gnr", "diamondrapids": "dmr", "goldmont": "glm",
             "tremont": "tnt"}
AMD_ONLY = {"xop", "fma4", "tbm", "sse4a", "3dnow", "3dnowa", "lwp", "mwaitx", "clzero"}
NEWEST = "dmr"


def oracle_chip(entry, host, sde):
    """'native', an SDE chip, or None (no reference available)."""
    need = set(entry["features"]) - {"evex512", "crc32"}
    if need <= host | {"mmx", "sse", "sse2", "fxsr", "no-evex512"}:
        return "native"
    if need & AMD_ONLY or not sde:
        return None
    return NEWEST


def compare(name, ran, refs, lowered):
    """A mismatch is a result that equals neither reference (-O2, -O0); the two references
    differing alone is "oracle unstable". Differences only under non-default MXCSR are apart."""
    o2, o0 = refs[0][0], refs[1][0]
    real, unstable = [], []
    for key in sorted(k for k in o2 if k[0] == name and k[1] in ran):
        if o2[key] != o0.get(key):
            unstable.append(key)
        if lowered.get(key) != o2[key] and (o2[key] == o0.get(key) or lowered.get(key) != o0.get(key)):
            real.append(key)
    if real:
        default = [k for k in real if k[2] == 0]
        pick = default or real
        row = {"r": "mismatch" if default else "mismatch-mxcsr",
               "variants": sorted({k[1] for k in pick}), "modes": sorted({k[2] for k in real})}
        if unstable:
            row["reference_unstable"] = len(unstable)
        return row
    if unstable:
        return {"r": "oracle-unstable", "variants": sorted({k[1] for k in unstable})[:4],
                "modes": sorted({k[2] for k in unstable})}
    return {"r": "ok"}


def first_difference(runner, low, low_chip, bits, ref, ref_chip, index, variant, mode, imms):
    """The first case whose raw bits differ: the reproducer."""
    a = runner.run([low, "-d", str(index), str(variant), str(mode)], low_chip, bits)[0].split("\n")
    b = runner.run([ref, "-d", str(index), str(variant), str(mode)], ref_chip, 64)[0].split("\n")
    diff = [(x.split(), y.split()) for x, y in zip(a, b) if x != y]
    if not diff:
        return {"imms": imms, "note": "no differing case in the dump (difference in the memory block)"}
    got, want = diff[0]
    return {"imms": imms, "mxcsr_mode": mode, "differing_cases": len(diff), "inputs": " ".join(w for w in got[4:] if not w.startswith("out=")),
            "lowered": got[-1][4:], "native": want[-1][4:]}


def run_rung(a, tools, cat, rung, names, work):
    """{name: row} with row['r'] one of: ok, mismatch, refused, partial (some immediates refused),
    crash, no-oracle, oracle-unstable."""
    build, runner = Build(a, tools, cat), Runner(a.sde)
    host = host_features()
    bits = st.RUNGS[rung][1]
    native_rung = a.native_rung and set(a.rung_features.get(rung, ["avx512f"])) - {
        "evex512"} <= host | NOT_CPUID
    if not native_rung and not a.sde:
        return {n: {"r": "skipped", "why": "no SDE and the host cannot run this rung"} for n in names}
    rows, todo = {}, []
    groups = {}
    for n in names:
        if bits == 32 and cat[n].get("x64_only"):
            rows[n] = {"r": "n/a", "why": "not available in 32-bit mode"}
            continue
        chip = oracle_chip(cat[n], host, a.sde)
        if chip is None:
            rows[n] = {"r": "no-oracle", "why": "no hardware or SDE reference (%s)" % ",".join(cat[n]["features"])}
        else:
            groups.setdefault(chip, []).append(n)
    jobs = [(chip, k, part) for chip, ns in sorted(groups.items()) for k, part in enumerate(chunks(cat, ns))]

    def one(job):
        chip, k, part = job
        tag = "%s_%s_%d" % (rung, chip, k)
        d = os.path.join(work, tag)
        os.makedirs(d, exist_ok=True)
        low, refused = build.compile(d, "low", part, rung, a.opt, {})
        left = [n for n in part if any((n, v) not in refused for v in range(len(cat[n].get("imms", [[]]))))]
        lh, lb = runner.results(low, None if native_rung else RUNG_CHIP[rung], bits, part)
        refs = []
        for opt in (2, 0):
            ref, bad = build.compile(d, "ref%d" % opt, part, None, opt, {})
            refs.append(runner.results(ref, None if chip == "native" else chip, 64, part))
        res = {}
        for n in part:
            variants = range(len(cat[n].get("imms", [[]])))
            ran = [v for v in variants if (n, v) not in refused]
            why = sorted({refused[(n, v)] for v in variants if (n, v) in refused})
            row = {}
            if not ran:
                row = {"r": "refused", "why": why[0]}
            elif n in refs[0][1] or n in refs[1][1]:
                row = {"r": "no-oracle", "why": "reference: " + (refs[0][1].get(n) or refs[1][1].get(n))}
            elif n in lb:
                row = {"r": "crash", "why": lb[n]}
            else:
                absent = [v for v in ran if (n, v, 0) not in refs[0][0] or (n, v, 0) not in refs[1][0]]
                if len(absent) == len(ran):
                    res[n] = {"r": "no-oracle", "why": "the reference does not compile"}
                    continue
                ran = [v for v in ran if v not in absent]
                row = compare(n, ran, refs, lh)
                if row["r"] == "mismatch" or row["r"] == "mismatch-mxcsr":
                    row.update(of=len(ran), tag=tag, index=part.index(n))
                    v, mode = row["variants"][0], row["modes"][0]
                    ref2 = os.path.join(d, "ref2.bin")
                    row["case"] = first_difference(runner, low, None if native_rung else RUNG_CHIP[rung], bits,
                                                   ref2, None if chip == "native" else chip,
                                                   part.index(n), v, mode, cat[n].get("imms", [[]])[v])
                if why:
                    row["refused_variants"] = len(variants) - len(ran)
                    row["why"] = why[0]
            res[n] = row
        return res

    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for res in pool.map(one, jobs):
            rows.update(res)
    return rows


NOT_CPUID = {"64bit", "cmov", "cx8", "fxsr", "idivq-to-divl", "macrofusion", "mmx", "nopl", "sse", "sse2",
             "vzeroupper", "x87", "slow-3ops-lea", "slow-incdec", "slow-unaligned-mem-16", "cx16", "sahf", "lm",
             "slow-unaligned-mem-32", "false-deps-popcnt", "fast-15bytenop", "fast-scalar-fsqrt",
             "fast-shld-rotate", "no-bypass-delay-mov", "crc32", "rdtscp", "fsgsbase"}


def select(cat, states, rung, only):
    """The names to test on a rung: what the pass claims to lower there (states file)."""
    names, skipped = [], {}
    idx = [r["name"] for r in states["rungs"]].index(rung) if states else None
    for n in sorted(cat):
        if only and not re.search(only, n):
            continue
        e = cat[n]
        if states:
            code = states["intrinsics"][n]["s"][idx]
            if states["codes"][code] not in ("lowered", "helper", "generic"):
                continue
        why = unsupported_class(n, e)
        if why:
            skipped[n] = why
        else:
            names.append(n)
    return names, skipped


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["run"])
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    ap.add_argument("--plugin", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--rung", required=True)
    ap.add_argument("--sde", default=os.environ.get("SDE") or "")
    ap.add_argument("--native-rung", action="store_true", help="run lowered code on the host where it can")
    ap.add_argument("--only")
    ap.add_argument("--all-states", action="store_true", help="also intrinsics that are native on the rung")
    ap.add_argument("--states")
    ap.add_argument("--catalog")
    ap.add_argument("--shard", help="I/N: every Nth intrinsic from the Ith (to split a long run)")
    ap.add_argument("--opt", type=int, default=2)
    ap.add_argument("--jobs", type=int, default=common.jobs())
    ap.add_argument("--result")
    ap.add_argument("--known", help="JSON of known mismatches; anything else fails")
    ap.add_argument("options", nargs="*", help="pass options after -- (mutation tests)")
    a = ap.parse_args()
    common.limit()
    a.plugin = os.path.abspath(a.plugin)
    if a.sde and not os.access(a.sde, os.X_OK):
        sys.exit("SDE %s is not executable" % a.sde)
    cat = st.load_catalog(a.catalog or os.path.join(common.MATRIXDIR, "intrinsics-llvm%d.json" % a.llvm))
    states_path = a.states or os.path.join(common.MATRIXDIR, "states-llvm%d.json" % a.llvm)
    states = None if a.all_states else common.load(states_path)
    tools = st.tools_of(a.llvm_bin, a.llvm)
    import matrix as support
    os.makedirs(a.work, exist_ok=True)
    a.rung_features, result, failed = {}, {}, False
    for rung in a.rung.split(","):
        cpu, bits, _ = st.RUNGS[rung]
        if bits == 32 and not have_lib32():
            print("%s: SKIP (no 32-bit C library)" % rung)
            continue
        a.rung_features[rung] = support.list_cells(tools["opt"], a.plugin, cpu, bits)[0]
        names, skipped = select(cat, states, rung, a.only)
        if a.shard:
            i, n = map(int, a.shard.split("/"))
            names = names[i::n]
            if i:
                skipped = {}
        rows = run_rung(a, tools, cat, rung, names, a.work)
        for n, why in skipped.items():
            rows[n] = {"r": "unsupported", "why": why}
        result[rung] = rows
        count = {}
        for row in rows.values():
            count[row["r"]] = count.get(row["r"], 0) + 1
        print("%s: %s" % (rung, " ".join("%s=%d" % kv for kv in sorted(count.items()))))
        known = common.load(a.known)["mismatches"] if a.known and os.path.exists(a.known) else {}
        bad = {n for n, row in rows.items() if row["r"] in ("mismatch", "mismatch-mxcsr", "crash")}
        expected = {n for n, k in known.items() if rung in k["rungs"]}
        for n in sorted(bad):
            tag = "KNOWN-MISMATCH" if n in expected else "MISMATCH"
            failed |= n not in expected
            row = rows[n]
            print("  %s %s %s %s" % (tag, rung, n, row["why"] if row["r"] == "crash" else
                                   "%s: immediates %s (%d of %d), MXCSR modes %s" % (
                                       row["r"], row["variants"][:4], len(row["variants"]), row["of"], row["modes"])))
            if "case" in row:
                print("      %s" % json.dumps(row["case"]))
        for n in sorted(expected - bad):
            if n in rows and rows[n]["r"] == "ok":
                print("  GONE %s %s no longer mismatches: remove it from the known list" % (rung, n))
                failed = True
    if a.result:
        with open(a.result, "w") as f:
            json.dump(result, f, indent=1, sort_keys=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
