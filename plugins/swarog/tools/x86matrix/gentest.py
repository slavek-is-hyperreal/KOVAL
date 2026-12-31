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
import signal
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402
import states as st  # noqa: E402

TESTDIR = os.path.join(common.ROOT, "test")

# ---- what is not tested, by class -------------------------------------------------------------
UNSUPPORTED = [
    ("prefetching gather and scatter: no observable result", r"(gather|scatter)pf|prefetch_\w*(gather|scatter)"),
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
    if base == "_Complex _Float16":
        return "C_F16", 4
    if base in ("__bfloat16", "__bf16"):
        return "C_BF16", 2
    m = re.match(r"__mmask(8|16|32|64)$", base)
    if m:
        return "C_MASK", int(m.group(1)) // 8
    for pat, n in ((r"^(unsigned |signed )?char$|^__int8$|^__u?int8(_t)?$", 1),
                   (r"^(unsigned |signed )?short( int)?$|^__u?int16(_t)?$", 2),
                   (r"long long|^__int64|^__u?int64(_t)?$", 8), (r"__int128", 16),
                   (r"^(unsigned |signed )?long( int)?$|^size_t$", 4),
                   (r"^(unsigned|signed)( int)?$|^(unsigned )?int$|^__u?int32(_t)?$|_ENUM$|^enum |^_MM_CMPINT", 4)):
        if re.search(pat, base):
            return "C_INT", n
    m = re.match(r"__v(\d+)(sf|df|qi|hi|si|di|du|qu|hu|su|hf|bf)$", base)
    if m:
        width = {"sf": 4, "df": 8, "hf": 2, "bf": 2, "qi": 1, "qu": 1, "hi": 2, "hu": 2, "si": 4, "su": 4,
                 "di": 8, "du": 8}[m.group(2)]
        kind = {"sf": "C_F32", "df": "C_F64", "hf": "C_F16", "bf": "C_BF16"}.get(m.group(2), "C_INT")
        return kind, int(m.group(1)) * width
    raise ValueError("unknown operand type %r" % t)


def index_param(name, entry):
    """The parameter of a gather or scatter that holds indices: the first integer vector after the base
    pointer, or, where the pointer comes last (AVX-512 gathers), the last one before it."""
    if not re.search(r"gather|scatter", name):
        return None
    ptr = next((i for i, p in enumerate(entry["params"]) if p["kind"] == "ptr"), None)
    if ptr is None:
        return None
    for i in [*range(ptr + 1, len(entry["params"])), *range(ptr - 1, -1, -1)]:
        p = entry["params"][i]
        # clang 18 declares the indices of _mm512_i32gather_ps as floats
        if re.match(r"__m(64|128|256|512)" + ("" if i < ptr else "i"), p["type"].replace("const ", "")):
            return i, "C_IDX64" if re.search(r"i64(gather|scatter)", name) else "C_IDX32"
    return None


def operands(name, entry):
    cls = [operand_class(p["type"]) if p["kind"] != "imm" else ("C_NONE", 0) for p in entry["params"]]
    idx = index_param(name, entry)
    if idx:
        cls[idx[0]] = (idx[1], cls[idx[0]][1])
    return cls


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
        cls = operands(n, e)
        if len(cls) > 64:
            raise ValueError("%s: more operands than gen_runtime.h holds" % n)
        cls = cls + [("C_NONE", 0)] * (64 - len(cls))
        roles, data, other = [], 0, 2
        for c, _ in cls:
            if c in ("C_INT", "C_F32", "C_F64", "C_F16", "C_BF16"):
                roles.append(data)
                data += 1
            else:
                roles.append(other)
                other += 1
        usesmem = any(c == "C_PTR" for c, _ in cls)
        fpenv = 1 if any(c in ("C_F32", "C_F64", "C_F16", "C_BF16") for c, _ in cls) or \
            re.search(r"_(ps|pd|ph|ss|sd|sh|pbh)($|_)|cvt", n) else 0
        rows.append('{"%s", %d, {%s}, {%s}, {%s}, %d, f%d, 0, %d, %d, %d, %d, %d}' % (
            n, len(e["params"]), ",".join(c for c, _ in cls), ",".join(str(b) for _, b in cls),
            ",".join(map(str, roles)), len(imms), i,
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
class BuildError(Exception):
    pass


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
            env["LLVM_DISABLE_SYMBOLIZATION"] = "1"
            env["TMPDIR"] = work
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
                if not re.search(r"PLEASE (submit|ATTACH)|Stack dump|frontend command failed", r.stderr):
                    raise BuildError("build %s: %s" % (tag, r.stderr[-1500:]))
                crashed = self.crashers(names, names, excluded, src, cmd, env)
                if not crashed:
                    raise BuildError("build %s: the compiler crashes, not on one intrinsic" % tag)
                for n in crashed:
                    for v in range(len(self.cat[n].get("imms", [[]]))):
                        bad[(n, v)] = "the compiler crashes (with the plugin)" if rung else "the compiler crashes"
            excluded.update(bad)
        raise BuildError("build %s does not converge" % tag)

    def crashers(self, names, part, excluded, src, cmd, env):
        """The intrinsics of `part` whose wrappers crash the compiler, by halving."""
        only = dict(excluded)
        for n in names:
            if n not in part:
                for v in range(len(self.cat[n].get("imms", [[]]))):
                    only[(n, v)] = "left out"
        probe = src[:-2] + ".probe.c"
        with open(probe, "w") as f:
            f.write(source(self.cat, names, only, 64))
        r = common.run([probe if x == src else x for x in cmd] + ["-c", "-o", probe + ".o"], env=env)
        if not r.returncode or not re.search(r"PLEASE (submit|ATTACH)|Stack dump|frontend command failed", r.stderr):
            return []
        if len(part) == 1:
            return part
        half = len(part) // 2
        return (self.crashers(names, part[:half], excluded, src, cmd, env)
                + self.crashers(names, part[half:], excluded, src, cmd, env))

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
    if os.environ.get("SWAROG_NO_LIB32"):
        return False  # test aid: behave as on a system without the 32-bit C library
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


RSS_LIMIT = 3000000 * 1024


def resident(group):
    """Resident bytes of the processes of one process group."""
    total = 0
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            with open("/proc/%s/stat" % d) as f:
                w = f.read().rsplit(")", 1)[1].split()
        except OSError:
            continue
        if int(w[2]) == group:
            total += int(w[21]) * resource.getpagesize()
    return total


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
        out, err = tempfile.TemporaryFile("w+"), tempfile.TemporaryFile("w+")
        p = subprocess.Popen(cmd, stdout=out, stderr=err, preexec_fn=pre, start_new_session=True)
        end, why = time.monotonic() + timeout, None
        while p.poll() is None:
            if time.monotonic() > end:
                why = "timeout"
            elif resident(p.pid) > RSS_LIMIT:
                why = "resident memory over %d MB" % (RSS_LIMIT >> 20)
            if why:
                os.killpg(p.pid, signal.SIGKILL)  # only the group this call started
                p.wait()
                break
            time.sleep(0.05)
        out.seek(0)
        err.seek(0)
        return out.read(), -1 if why else p.returncode, why or err.read()[-500:]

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
                raise BuildError("%s produced nothing under %s: rc %s %s" % (binary, chip, rc, err))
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
    return "tgl" if "avx512vp2intersect" in need else NEWEST  # the newest chips lost it


def lane_width(name):
    """Bytes of a floating point element of the result, or 0. pch and sch: pairs of halves."""
    m = re.search(r"_(ps|ss|pd|sd|ph|sh|pch|sch)($|_)", name)
    return {"ps": 4, "ss": 4, "pd": 8, "sd": 8}.get(m.group(1), 2) if m else 0


def is_nan(chunk, width):
    frac = {2: 10, 4: 23, 8: 52}[width]
    body = int.from_bytes(bytes.fromhex(chunk), "little") & ((1 << (8 * width - 1)) - 1)
    return body > (((1 << (8 * width - 1 - frac)) - 1) << frac)


# SDE 10.17 gives the default NaN for 0 * infinity + NaN in the FP16 fused forms; Intel's manual and real processors
# give the NaN of the addend, as the lowering does (docs/stage5c-fp16b.md)
FP16_FUSED = re.compile(r"_(f(n)?m(add|sub|addsub|subadd)(_round)?_(ph|sh)|(f?c?mul|fc?madd)(_round)?_(pch|sch))$")


def fused_nan(x, y, z):
    """(NaN of x * y + z by the manual or None where no operand is one, did the addend win over 0 * infinity)."""
    for v in (x, y):
        if v & 0x7fff > 0x7c00:
            return v | 0x200, False
    if z is None or z & 0x7fff <= 0x7c00:
        return None, False
    return z | 0x200, {x & 0x7fff, y & 0x7fff} == {0, 0x7c00}


def emulator_nan(name, inputs, at, low, ref):
    """Is the 16-bit element at byte `at` such a case? Its operands decide, each in its own role."""
    if not FP16_FUSED.search(name) or ref != "00fe":
        return False
    fields = [bytes.fromhex(t) for n, _, t in (f.partition("=") for f in inputs.split()) if n.startswith("in")]
    vectors = [v for v in fields if len(v) >= 16]  # masks are shorter
    product = "mul" in name
    if product and "_mask_" in name:
        vectors = vectors[1:]  # the first one only fills the elements that the mask leaves out
    if len(vectors) != (2 if product else 3):
        return False
    came = int.from_bytes(bytes.fromhex(low), "little")
    half = lambda v, i: int.from_bytes(v[i:i + 2], "little")
    if not name.endswith("ch"):
        nan, won = fused_nan(*(half(v, at) for v in vectors))
        return won and nan == came
    # complex: t = a.x * b.re + c, then t -/+ a.y * b.im (x is the part asked for, y the other one)
    here, pair = at, at & ~3
    other = pair + 2 if here == pair else pair
    a, b = vectors[:2]
    t, first = fused_nan(half(a, here), half(b, pair), None if product else half(vectors[2], here))
    if t is None:
        return False
    nan, second = fused_nan(half(a, other), half(b, pair + 2), t)
    return nan == came == t and (first or second)


# differing keys of one intrinsic that are examined case by case: more than any function has (256 immediates, 7 modes),
# so that a difference with a known reason cannot hide another one
MAX_KEYS = 2000


def spread(keys, n):
    return keys if len(keys) <= n else [keys[j * len(keys) // n] for j in range(n)]


def dump(runner, binary, chip, bits, index, keys):
    """{(variant, mode, case): {"in": text, "out": hex, "mem": hex}} of the given keys."""
    args = [binary, "-d"]
    for v, mode in keys:
        args += [str(index), str(v), str(mode)]
    out, rc, err = runner.run(args, chip, bits)
    res = {}
    for line in out.split("\n"):
        w = line.split()
        if len(w) > 5 and w[0] == "D":
            f = dict(x.split("=", 1) for x in w[5:])
            res[(int(w[2]), int(w[3]), int(w[4]))] = {
                "in": " ".join(x for x in w[5:] if not x.startswith("out=")), "out": f.get("out", ""),
                "mem": f.get("mem", "")}
    if not out.rstrip().endswith("END"):
        raise BuildError("the dump of %s did not finish (rc %s %s)" % (os.path.basename(binary), rc, err[-200:]))
    return res


def compare(name, index, ran, lowered, refs, dumps):
    """Compare the lowered program with the references built at -O2 and -O0.

    A key is (variant, MXCSR mode). Where both references agree, a different lowered hash is a
    mismatch. Where they disagree, the key is examined case by case and element by element: a
    mismatch is an element that equals neither reference. dumps(which, keys) gives the cases.
    """
    o2, o0 = refs[0][0], refs[1][0]
    keys = sorted(k[1:] for k in o2 if k[0] == name and k[1] in ran)
    differ = [k for k in keys if lowered.get((name, *k)) != o2[(name, *k)]
              or o2[(name, *k)] != o0.get((name, *k))]
    stable = [k for k in differ if o2[(name, *k)] == o0.get((name, *k))]
    unstable = [k for k in differ if k not in stable]
    if not differ:
        return {"r": "ok"}
    examined = sorted(spread(stable, MAX_KEYS) + spread(unstable, MAX_KEYS))
    low, ref2, ref0 = (dumps(w, examined) for w in ("low", "ref2", "ref0"))
    width = lane_width(name)
    step = 2 * (width or 1)
    failing, unstable_cases, nan_only, first, real, emulator = set(), 0, bool(width), None, {}, True
    for key in sorted(ref2):
        a, b, c = low.get(key), ref2[key], ref0.get(key)
        if a is None or c is None:
            raise BuildError("a dumped case is missing: %s %s" % (name, key))
        if b != c:
            unstable_cases += 1
        if a["out"] == b["out"] and a["mem"] == b["mem"]:
            continue
        bad = a["mem"] != b["mem"] and a["mem"] != c["mem"]
        for k in range(0, len(a["out"]), step):
            x, y, z = a["out"][k:k + step], b["out"][k:k + step], c["out"][k:k + step]
            if x != y and x != z:
                bad = True
                emulator = emulator and emulator_nan(name, a["in"], k // 2, x, y)
                if not (width and is_nan(x, width) and is_nan(y, width)):
                    nan_only = False
                    real.setdefault(key[:2], key)
        if bad:
            failing.add(key)
            if a["mem"] != b["mem"]:
                nan_only = emulator = False
                real.setdefault(key[:2], key)
            # the reproducer: the default mode first
            if first is None or (key[1] != 0, key) < (first[1] != 0, first):
                first = key
    # a hash that differs although no dumped byte does: memory beyond the dumped 64 bytes
    hidden = [k for k in spread(stable, MAX_KEYS) if not any(f[:2] == k for f in failing)]
    if not failing and not hidden:
        row = {"r": "oracle-unstable", "unstable_cases": unstable_cases,
               "modes": sorted({k[1] for k in unstable}), "variants": sorted({k[0] for k in unstable})[:4]}
        if len(unstable) > MAX_KEYS:
            row["keys_not_examined"] = len(unstable) - MAX_KEYS
        return row
    bad_keys = sorted({f[:2] for f in failing} | set(hidden))
    default = [k for k in bad_keys if k[1] == 0]
    row = {"r": "mismatch" if default else "mismatch-mxcsr",
           "variants": sorted({k[0] for k in (default or bad_keys)}), "modes": sorted({k[1] for k in bad_keys}),
           "failing_cases": len(failing), "keys_differing": len(differ), "keys_examined": len(examined),
           "_failing": failing | {(v, m, -1) for v, m in hidden}}
    # [immediate variant, MXCSR mode] with a difference that is not one not-a-number for another, one case of the first
    row["real"] = [list(k) for k in sorted(set(real) | set(hidden))][:40]
    if emulator and failing and not hidden:
        row["cause"] = "emulnan"  # every differing element is that case
    if real:
        k = real[min(real, key=lambda q: (q[1] != 0, q))]
        row["real_case"] = {"variant": k[0], "mxcsr_mode": k[1], "inputs": low[k]["in"],
                            "lowered": low[k]["out"], "native": ref2[k]["out"]}
    if unstable_cases:
        row["unstable_cases"] = unstable_cases
    if first:
        a, b = low[first], ref2[first]
        row["case"] = {"variant": first[0], "mxcsr_mode": first[1], "case": first[2], "inputs": a["in"],
                       "lowered": a["out"], "native": b["out"], "nan_only": nan_only}
    else:
        row["case"] = {"note": "no dumped case differs: the difference is in the memory block"}
    return row


def scrub(text, work):
    """No local path in a stored message."""
    for path, tag in ((work, "<work>"), (common.ROOT, "<swarog>")):
        text = text.replace(os.path.abspath(path), tag)
    return re.sub(r"(?<![\w<>])(/[\w.+-]+){2,}/", "<path>/", text)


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
        groups.setdefault(chip or "none", []).append(n)
    jobs = [(chip, k, part) for chip, ns in sorted(groups.items()) for k, part in enumerate(chunks(cat, ns))]

    def one(job):
        chip, k, part = job
        tag = "%s_%s_%d" % (rung, chip, k)
        d = os.path.join(work, tag)
        os.makedirs(d, exist_ok=True)
        low, refused = build.compile(d, "low", part, rung, a.opt, {})
        if chip == "none":  # nothing to compare with: only whether it builds
            whys = {n: [refused.get((n, v)) for v in range(len(cat[n].get("imms", [[]])))] for n in part}
            return {n: {"r": "refused", "why": w[0]} if all(w) else
                    {"r": "no-oracle", "why": "no hardware or SDE reference (%s)" % ",".join(cat[n]["features"])} for n, w in whys.items()}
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
                chips = {"low": (low, None if native_rung else RUNG_CHIP[rung], bits)}
                for opt in (2, 0):
                    chips["ref%d" % opt] = (os.path.join(d, "ref%d.bin" % opt), None if chip == "native" else chip, 64)

                def dumps(which, keys):
                    binary, c, b = chips[which]
                    return dump(runner, binary, c, b, part.index(n), keys)

                row = compare(n, part.index(n), ran, lh, refs, dumps)
                if "case" in row and "variant" in row["case"]:
                    row["case"]["imms"] = cat[n].get("imms", [[]])[row["case"]["variant"]]
                if "variants" in row:
                    row["of"] = len(ran)
                if why:
                    row["refused_variants"] = len(variants) - len(ran)
                    row["why"] = why[0]
            res[n] = row
        return res

    def guarded(job):
        try:
            return one(job)
        except (BuildError, ValueError) as e:
            return {n: {"r": "build-failed", "why": str(e)[:600]} for n in job[2]}

    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for res in pool.map(guarded, jobs):
            rows.update(res)
    for row in rows.values():
        if "why" in row:
            row["why"] = scrub(row["why"], work)
    return rows


NOT_CPUID = {"64bit", "cmov", "cx8", "fxsr", "idivq-to-divl", "macrofusion", "mmx", "nopl", "sse", "sse2",
             "vzeroupper", "x87", "slow-3ops-lea", "slow-incdec", "slow-unaligned-mem-16", "cx16", "sahf", "lm",
             "slow-unaligned-mem-32", "false-deps-popcnt", "fast-15bytenop", "fast-scalar-fsqrt",
             "fast-shld-rotate", "no-bypass-delay-mov", "crc32", "rdtscp", "fsgsbase"}


def known_entry(known, rung, name, result, case=None):
    """The entry of the known list (by "name" or by a "match" expression) that covers a difference."""
    for e in known:
        if rung in e["rungs"] and result in e["results"] and (
                e.get("name") == name or ("match" in e and re.search(e["match"], name))):
            if e.get("nan_only") and not (case or {}).get("nan_only"):
                continue  # listed for NaN payloads only: a wrong value is not excused
            return e
    return None


# clang 18 to 23 checks the rounding number of these scalar forms not at all: the catalogue has every byte, and one that Intel
# does not define stops the compiler, also for the reference ("Cannot select")
UNCHECKED_ROUNDING = re.compile(r"_mm_(mask3_fn?msub_round_s[dsh]|maskz_fc?madd_round_sch)$")


def defined_rounding(cat):
    """Leaves those functions the numbers that Intel defines: the current direction and the four with exceptions off."""
    for n, e in cat.items():
        if UNCHECKED_ROUNDING.match(n) and "imms" in e:
            e["imms"] = [x for x in e["imms"] if x[-1] in (4, 8, 9, 10, 11)]


def select(cat, states, rung, only, codes=("lowered", "helper", "generic")):
    """The names to test on a rung: what the pass claims to lower there (states file)."""
    names, skipped = [], {}
    idx = [r["name"] for r in states["rungs"]].index(rung) if states else None
    for n in sorted(cat):
        if only and not re.search(only, n):
            continue
        e = cat[n]
        if states:
            code = states["intrinsics"][n]["s"][idx]
            if states["codes"][code] not in codes:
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
    ap.add_argument("--codes", default="lowered,helper,generic", help="states (of the rung) to test")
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
    defined_rounding(cat)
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
        names, skipped = select(cat, states, rung, a.only, tuple(a.codes.split(",")))
        if a.shard:
            i, n = map(int, a.shard.split("/"))
            names = names[i::n]
            if i:
                skipped = {}
        rows = run_rung(a, tools, cat, rung, names, a.work)
        if states:
            idx = [r["name"] for r in states["rungs"]].index(rung)
            for n, row in rows.items():
                row["origin"] = states["codes"][states["intrinsics"][n]["s"][idx]]
        for n, why in skipped.items():
            rows[n] = {"r": "unsupported", "why": why}
        result[rung] = {n: {k: v for k, v in row.items() if k != "_failing"} for n, row in rows.items()}
        count = {}
        for row in rows.values():
            count[row["r"]] = count.get(row["r"], 0) + 1
        print("%s: %s" % (rung, " ".join("%s=%d" % kv for kv in sorted(count.items()))))
        known = common.load(a.known)["mismatches"] if a.known and os.path.exists(a.known) else []
        bad = {n for n, row in rows.items() if row["r"] in ("mismatch", "mismatch-mxcsr", "crash", "build-failed")}
        # LLVM legalises generic IR for the default FP environment: listed, but not a failure
        fpenv = {n for n in bad if rows[n]["r"] == "mismatch-mxcsr" and rows[n].get("origin") == "generic"}
        for n in sorted(bad):
            entry = known_entry(known, rung, n, rows[n]["r"], rows[n].get("case"))
            tag = "EMULATOR" if "cause" in rows[n] else "KNOWN-MISMATCH" if entry else "FPENV (generic IR)" if n in fpenv else "MISMATCH"
            failed |= not entry and n not in fpenv and "cause" not in rows[n]
            row = rows[n]
            print("  %s %s %s %s" % (tag, rung, n, row["why"][:200] if "variants" not in row else
                                   "%s: immediates %s (%d of %d), MXCSR modes %s" % (
                                       row["r"], row["variants"][:4], len(row["variants"]), row["of"], row["modes"])))
            if "case" in row:
                print("      %s" % json.dumps(row["case"]))
        # an intrinsic listed by name that now matches must leave the list
        for entry in known:
            n = entry.get("name")
            if n and rung in entry["rungs"] and rows.get(n, {}).get("r") == "ok":
                print("  GONE %s %s no longer mismatches: remove it from the known list" % (rung, n))
                failed = True
    if a.result:
        with open(a.result, "w") as f:
            json.dump(result, f, indent=1, sort_keys=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
