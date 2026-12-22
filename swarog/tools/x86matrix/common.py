# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Shared parts of the x86 matrix tools: running clang, wrapper functions, attribution of errors."""
import json
import os
import re
import resource
import subprocess

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
MATRIXDIR = os.path.join(ROOT, "matrix", "x86")
MEM_LIMIT = 4000000 * 1024

FRONT = ["-ffreestanding", "-w", "-ferror-limit=0", "-fno-caret-diagnostics", "-fno-color-diagnostics"]
PRELUDE = "#include <immintrin.h>\n#include <x86intrin.h>\n"
# 32-bit front ends: the Pentium M with its SSE2 switched on
M32 = ["-m32", "-march=pentium-m", "-msse2"]


def limit():
    """ulimit -v / -c, inherited by every compiler and generated program. Only the soft limit is
    lowered: Intel SDE needs more address space and raises it again (gentest.py)."""
    hard = resource.getrlimit(resource.RLIMIT_AS)[1]
    soft = MEM_LIMIT if hard == resource.RLIM_INFINITY else min(MEM_LIMIT, hard)
    resource.setrlimit(resource.RLIMIT_AS, (soft, hard))
    # 1 byte, not 0: the kernel honours 0 for core files but still starts a piped core handler,
    # which costs seconds per crashing compiler; 1 is its "do not dump" value
    hard = resource.getrlimit(resource.RLIMIT_CORE)[1]
    resource.setrlimit(resource.RLIMIT_CORE, (1 if hard else 0, hard))


def run(cmd, timeout=900, env=None, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=env, **kw)


def tool(llvm_bin, major, name):
    if not llvm_bin and os.path.isdir("/usr/lib/llvm-%d/bin" % major):
        llvm_bin = "/usr/lib/llvm-%d/bin" % major
    if llvm_bin:
        return os.path.join(llvm_bin, name)
    return "%s-%d" % (name, major)


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def dump_lines(obj, big):
    """JSON with one line per entry of the key `big`, for readable diffs."""
    out = ["{"]
    for k, v in obj.items():
        if k != big:
            out.append(" %s: %s," % (json.dumps(k), json.dumps(v)))
    out.append(" %s: {" % json.dumps(big))
    out.append(",\n".join("  %s: %s" % (json.dumps(n), json.dumps(v, separators=(",", ":")))
                          for n, v in obj[big].items()))
    out.append(" }\n}")
    return "\n".join(out) + "\n"


def attr(features):
    return ('__attribute__((target("%s"))) ' % ",".join(features)) if features else ""


# ---- wrapper functions ------------------------------------------------------------------------
# One intrinsic call, operands read from memory and the result written to memory, so that nothing
# passes in registers (x87 returns quiet signalling NaNs on i386) and nothing is constant.
SLOT = 64          # bytes per operand in the input block


def pointee_is_const(t):
    return t.startswith("const ") or " const" in t


def wrapper(symbol, entry, imms=(), features=None, qualifier="__attribute__((noinline)) "):
    """C source (one line) of the wrapper of a catalogue entry with the given immediate values."""
    body, args, it, pointers = [], [], iter(imms), 0
    for i, p in enumerate(entry["params"]):
        if p["kind"] == "imm":
            args.append(str(next(it)))
        elif p["kind"] == "ptr":
            args.append("(%s)(void *)(mem + %d)" % (p["type"], 256 * min(pointers, 2)))
            pointers += 1
        else:
            body.append("%s a%d; __builtin_memcpy(&a%d, in + %d, sizeof a%d);" % (p["type"], i, i, i * SLOT, i))
            args.append("a%d" % i)
    call = "%s(%s)" % (entry["name"], ", ".join(args))
    if entry.get("void"):
        body.append(call + ";")
    else:
        body.append("__auto_type r = %s; __builtin_memcpy(out, &r, sizeof r);" % call)
    return "%s%svoid %s(const unsigned char *in, unsigned char *out, unsigned char *mem) { %s }" % (
        attr(features if features is not None else entry.get("features", ())), qualifier, symbol, " ".join(body))


def jobs():
    """Parallel compiles: SWAROG_JOBS, else 3."""
    return int(os.environ.get("SWAROG_JOBS", "3"))


def errors_by_line(stderr, filename):
    """{line: [messages]} of the errors attributed to `filename`; other errors are returned too."""
    out, other = {}, []
    pat = re.compile(r"^(.*?):(\d+):\d+: (?:fatal )?error: (.*)$")
    for line in stderr.splitlines():
        m = pat.match(line)
        if m and os.path.basename(m.group(1)) == filename:
            out.setdefault(int(m.group(2)), []).append(m.group(3))
        elif m or line.startswith("error:"):
            other.append(line)
    return out, other
