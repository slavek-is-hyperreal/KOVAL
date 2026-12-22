#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Does every catalogued C intrinsic compile as C++, and does it become the same llvm.x86.* calls?

  cpp_check.py --llvm 19 [--llvm-bin DIR] --catalog intrinsics-llvm19.json --work DIR -o cpp-llvm19.json

The same one-call wrappers are compiled by the same clang once as C and once as C++, for 64-bit and
for the 32-bit Pentium M front end; the compile errors and the llvm.x86.* callees are compared.
Where a parameter is an enum, the immediate is cast to it: C++ has no conversion from int, a
program passes the named constant. X86TOOLS names the directory of common.py and states.py when
this file is not next to them.
"""
import argparse
import json
import os
import re
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.environ.get("X86TOOLS") or os.path.dirname(os.path.abspath(__file__)))
import common  # noqa: E402
from states import load_catalog  # noqa: E402

CHUNK = 1200
ENUM = re.compile(r"_ENUM\b|^enum ")


def picks(entry):
    imms = entry.get("imms", [[]])
    return [imms[k] for k in sorted({0, len(imms) - 1, len(imms) // 2, min(len(imms) - 1, 8), min(len(imms) - 1, 31)})]


def line_of(symbol, entry, imms, cxx):
    if not cxx:
        return common.wrapper(symbol, entry, imms)
    it, cast = iter(imms), []
    for p in entry["params"]:
        if p["kind"] == "imm":
            v = next(it)
            cast.append("(%s)%d" % (p["type"], v) if ENUM.search(p["type"]) else v)
    line = common.wrapper(symbol, entry, cast).replace("__auto_type r", "auto r")
    if re.match(r"_(encl[suv]|pconfig)_u32$", entry["name"]):
        # these take size_t[], recorded by the catalogue as its 64-bit spelling
        line = line.replace("(unsigned long *)", "(__SIZE_TYPE__ *)")
    # the tile type of AMX has const members: C++ wants them given where C leaves the variable alone
    return 'extern "C" ' + re.sub(r"(__tile1024i a\d+);", r"\1{16, 64, {}};", line)


def callees(text):
    bodies = {}
    for m in re.finditer(r"^define [^@]*@([\w.$]+)\(.*?^}", text, re.M | re.S):
        bodies[m.group(1)] = set(re.findall(r"@([\w.$]+)\(", m.group(0).split("{", 1)[1]))

    def reach(sym):
        seen, todo, out = set(), [sym], set()
        while todo:
            for c in bodies.get(todo.pop(), ()):
                if c in bodies and c not in seen:
                    seen.add(c)
                    todo.append(c)
                elif c.startswith(("llvm.x86.", "llvm.fma", "llvm.pdep", "llvm.pext")):
                    out.add(c)
        return out
    return bodies, reach


def compile_all(clang, cat, work, cxx, m32):
    """{name: sorted callees}, {name: first error}."""
    names, calls, errors = sorted(cat), {}, {}
    tag = ("cxx" if cxx else "c") + ("32" if m32 else "64")
    for start in range(0, len(names), CHUNK):
        todo = [("t%d_%d" % (start + i, j), n, imms)
                for i, n in enumerate(names[start:start + CHUNK]) for j, imms in enumerate(picks(cat[n]))]
        while True:
            src = os.path.join(work, "%s_%d.%s" % (tag, start, "cpp" if cxx else "c"))
            with open(src, "w") as f:
                f.write(common.PRELUDE)
                for sym, n, imms in todo:
                    f.write(line_of(sym, cat[n], imms, cxx) + "\n")
            ir = src + ".ll"
            r = common.run([clang, "-O2", "-Xclang", "-disable-llvm-passes", "-S", "-emit-llvm", *common.FRONT,
                            "-Wno-argument-outside-range", *(common.M32 if m32 else []), *(["-x", "c++"] if cxx else []), src, "-o", ir])
            if not r.returncode:
                break
            errs, other = common.errors_by_line(r.stderr, os.path.basename(src))
            if other or not errs:
                sys.exit("%s: %s %s" % (tag, other[:5], r.stderr[:1000]))
            head = common.PRELUDE.count("\n") + 1
            bad = {line - head: msgs[0] for line, msgs in errs.items()}
            for k, msg in bad.items():
                errors.setdefault(todo[k][1], msg)
            todo = [u for k, u in enumerate(todo) if u[1] not in errors]
        with open(ir) as f:
            bodies, reach = callees(f.read())
        os.unlink(ir)
        for sym, n, _ in todo:
            assert sym in bodies, sym
            calls.setdefault(n, set()).update(reach(sym))
        print(tag, start, len(errors), flush=True)
    return {n: sorted(c) for n, c in calls.items()}, errors


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    ap.add_argument("--catalog", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("-o", "--output", required=True)
    ap.add_argument("--only", help="comma-separated names: check these again and replace their rows in the output")
    a = ap.parse_args()
    common.limit()
    os.makedirs(a.work, exist_ok=True)
    cat = load_catalog(a.catalog)
    clang = common.tool(a.llvm_bin, a.llvm, "clang")
    old = None
    if a.only:
        old = common.load(a.output)
        cat = {n: cat[n] for n in a.only.split(",")}
    out = {"format": "swarog-x86-cpp", "version": 0, "llvm": a.llvm, "functions": len(cat), "bits": {}}
    for bits, m32 in (("64", False), ("32", True)):
        c, c_err = compile_all(clang, cat, a.work, False, m32)
        x, x_err = compile_all(clang, cat, a.work, True, m32)
        out["bits"][bits] = {
            "c_fails": sorted(c_err),
            "cpp_fails": sorted(x_err),
            "cpp_only_fails": {n: x_err[n] for n in sorted(set(x_err) - set(c_err))},
            "c_only_fails": {n: c_err[n] for n in sorted(set(c_err) - set(x_err))},
            "calls_differ": {n: [c[n], x[n]] for n in sorted(set(c) & set(x)) if c[n] != x[n]},
            "compared": len(set(c) & set(x)),
        }
    if old:
        for bits, r in out["bits"].items():
            prev = old["bits"][bits]
            again = set(cat)
            for key in ("c_fails", "cpp_fails"):
                r[key] = sorted((set(prev[key]) - again) | set(r[key]))
            for key in ("cpp_only_fails", "c_only_fails", "calls_differ"):
                r[key] = dict({n: v for n, v in prev[key].items() if n not in again}, **r[key])
            # a name is compared when it compiles as both
            was = len(again - set(prev["c_fails"]) - set(prev["cpp_fails"]))
            r["compared"] = prev["compared"] - was + r["compared"]
        out["functions"] = old["functions"]
    with open(a.output, "w", encoding="utf-8") as f:
        json.dump(out, f, sort_keys=True, separators=(",", ":"))
        f.write("\n")
    for bits, r in out["bits"].items():
        print(bits, "compared", r["compared"], "cpp-only", len(r["cpp_only_fails"]), "c-only", len(r["c_only_fails"]),
              "calls differ", len(r["calls_differ"]))


if __name__ == "__main__":
    main()
