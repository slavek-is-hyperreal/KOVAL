#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""State of every C intrinsic on every rung, by running the pass and llc.

  states.py --llvm 18 --plugin <so> [--llvm-bin DIR] --work DIR --rungs a,b,... -o FILE

For each rung the wrappers of all intrinsics (tools/x86matrix/catalog.py) are compiled by clang to
front-end IR, lowered by opt with the plugin (refused functions are named by its diagnostics, then
removed), and compiled by llc for the rung's CPU. The states:

  native       the CPU has what the intrinsic needs
  lowered      a rule of the pass rewrote an llvm.x86.* call
  helper       as lowered, and the rule names a bitcode helper
  generic      the CPU lacks the feature, but clang emits only generic IR: LLVM's own legalisation
  opt-in       refused unless an opt-in key is given
  refused      a rule forbids lowering
  not-covered  no lowering exists (or llc cannot compile the result)
  n/a          clang cannot compile the call for this rung (64-bit forms on a 32-bit CPU)
  crash        opt aborts in or after the pass (assertion, or its verifier on invalid IR): a bug. This is
               opt's view; clang -fpass-plugin does not verify and may build a wrong program

"Accepted by the pass and by llc" is not a proof of equal results: see the test generator.
"""
import argparse
import json
import os
import re
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "automagicon"))
sys.dont_write_bytecode = True
import common  # noqa: E402
import catalog  # noqa: E402
import matrix as support  # noqa: E402  (tools/automagicon/matrix.py: the listing of the pass)
import automagicon  # noqa: E402

# rung name -> (LLVM CPU, bits, XED chip that stands for it). XED has no Pentium M: PENTIUM4 has the
# same SIMD level (SSE2, no SSE3). LLVM names a CPU once; XED chips are Intel's or AMD's own names.
RUNGS = {
    "pentium-m-m32": ("pentium-m", 32, "PENTIUM4"),
    "x86-64": ("x86-64", 64, "PENTIUM4"),
    "core2": ("core2", 64, "MEROM"),
    "penryn": ("penryn", 64, "PENRYN"),
    "nehalem": ("nehalem", 64, "NEHALEM"),
    "westmere": ("westmere", 64, "WESTMERE"),
    "sandybridge": ("sandybridge", 64, "SANDYBRIDGE"),
    "ivybridge": ("ivybridge", 64, "IVYBRIDGE"),
    "haswell": ("haswell", 64, "HASWELL"),
    "broadwell": ("broadwell", 64, "BROADWELL"),
    "skylake": ("skylake", 64, "SKYLAKE"),
    "skylake-avx512": ("skylake-avx512", 64, "SKYLAKE_SERVER"),
    "icelake-server": ("icelake-server", 64, "ICE_LAKE_SERVER"),
    "alderlake": ("alderlake", 64, "ALDER_LAKE"),
    "sapphirerapids": ("sapphirerapids", 64, "SAPPHIRE_RAPIDS"),
    "graniterapids": ("graniterapids", 64, "GRANITE_RAPIDS"),
    "diamondrapids": ("diamondrapids", 64, "DIAMOND_RAPIDS"),
    "goldmont": ("goldmont", 64, "GOLDMONT"),
    "tremont": ("tremont", 64, "TREMONT"),
    "znver2": ("znver2", 64, "AMD_ZEN2"),
    "znver4": ("znver4", 64, "AMD_ZEN4"),
}
# worst first: the state of an intrinsic whose immediates differ
ORDER = ("crash", "not-covered", "refused", "opt-in", "n/a", "lowered", "helper", "generic", "native")
CODE = {"native": "N", "lowered": "L", "helper": "H", "generic": "G", "opt-in": "O", "refused": "R",
        "not-covered": "-", "n/a": ".", "crash": "X"}
CHUNK = 1500


def representative(entry):
    """The immediates whose state is determined: a spread, with the compare predicates."""
    imms = entry.get("imms")
    if not imms:
        return [()]
    n = len(imms)
    pick = sorted({0, n - 1, n // 2, min(n - 1, 7), min(n - 1, 8), min(n - 1, 17), min(n - 1, 31)})
    return [tuple(imms[i]) for i in pick]


# An ordinary Linux program, not freestanding: there SWARog Runtime may ask the system (docs/runtime.md).
# The macro keeps immintrin.h from including mm_malloc.h, which needs a C library.
# clang reports a sampled immediate outside the documented range as an error only beside other errors in
# the file, although -w lets it pass alone: without this option such a function would look absent.
HOSTED = ["-D__MM_MALLOC_H" if f == "-ffreestanding" else f for f in common.FRONT] + ["-Wno-argument-outside-range"]


def front_end(clang, opt, work, cat, units, bits):
    """One bitcode file per chunk; {symbol: name} and the symbols clang cannot compile."""
    files, missing = [], set()
    for c, chunk in enumerate(units):
        todo = list(chunk)
        while True:
            src = os.path.join(work, "u%d_%d.c" % (bits, c))
            with open(src, "w") as f:
                f.write(common.PRELUDE)
                for sym, name, imms in todo:
                    f.write(common.wrapper(sym, cat[name], imms) + "\n")
            bc = src[:-2] + ".bc"
            r = common.run([clang, "-O2", "-Xclang", "-disable-llvm-passes", "-emit-llvm", "-c",
                            *HOSTED, *(common.M32 if bits == 32 else []), src, "-o", bc])
            if not r.returncode:
                # inline the header functions now: llvm-extract later makes internal functions
                # external, and an orphan of a removed wrapper would still be lowered
                r = common.run([opt, "-passes=always-inline,globaldce", bc, "-o", bc])
                if r.returncode:
                    sys.exit("inlining: %s" % r.stderr[:500])
                break
            errs, other = common.errors_by_line(r.stderr, os.path.basename(src))
            if other or not errs:
                sys.exit("front end: %s %s" % (other[:5], r.stderr[:500]))
            head = common.PRELUDE.count("\n") + 1
            bad = {line - head for line in errs}
            missing |= {todo[k][0] for k in bad}
            todo = [u for k, u in enumerate(todo) if k not in bad]
        files.append((bc, [u[0] for u in todo]))
    # "n/a" says that the function does not exist here: believe it only when it also fails alone
    alone = os.path.join(work, "alone%d.c" % bits)
    for sym, name, imms in (u for chunk in units for u in chunk if u[0] in missing):
        with open(alone, "w") as f:
            f.write(common.PRELUDE + common.wrapper(sym, cat[name], imms) + "\n")
        if not common.run([clang, "-fsyntax-only", *HOSTED, *(common.M32 if bits == 32 else []), alone]).returncode:
            sys.exit("front end: %s was left out of its file, but compiles alone" % name)
    return files, missing


DIAG = re.compile(r"^swarog: cannot lower (\S+) in function (\w+).*?: (.*) \(target [\w.-]+\)$")


def refusal(why):
    if "no lowering exists" in why or "unclassified" in why or "not an intrinsic of LLVM" in why:
        return "not-covered"
    if "; opt-in '" in why:
        return "opt-in"
    return "refused"


def crashing(tools, plugin, cpu, bc, work, syms):
    """The functions of `syms` on which the pass dies without a diagnostic, by halving."""
    part = os.path.join(work, "part.bc")
    extract(tools, bc, part, syms, work)
    env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
    env["LLVM_DISABLE_SYMBOLIZATION"] = "1"
    r = common.run([tools["opt"], "-load-pass-plugin=" + plugin, "-passes=swarog-lower",
                    "-swarog-target-cpu=" + cpu, "-disable-output", part], env=env)
    if not r.returncode or any(DIAG.match(line) for line in r.stderr.splitlines()):
        return {}
    if len(syms) == 1:
        return {syms[0]: "the pass crashes: %s" % crash_line(r.stderr)}
    half = len(syms) // 2
    out = crashing(tools, plugin, cpu, bc, work, syms[:half])
    out.update(crashing(tools, plugin, cpu, bc, work, syms[half:]))
    return out


def crash_line(stderr):
    """The assertion, verifier complaint or LLVM ERROR of a crashed tool."""
    m = re.search(r"Assertion `(.*?)' failed", stderr)
    if m:
        return "assertion %s" % m.group(1)[:120]
    m = re.search(r"^(Invalid [^\n]*|[^\n]*does not dominate[^\n]*|LLVM ERROR: [^\n]*)$", stderr, re.M)
    return m.group(1)[:120] if m else "no message"


def callers(tools, bc, name, work):
    """The wrappers that reach the function `name` in the module."""
    ll = os.path.join(work, "callers.ll")
    r = common.run([tools["opt"], "-S", bc, "-o", ll])
    if r.returncode:
        sys.exit("disassembly: %s" % r.stderr[:500])
    bodies = {}
    with open(ll) as f:
        for m in re.finditer(r"^define [^@]*@([\w.]+)\(.*?^}", f.read(), re.M | re.S):
            bodies[m.group(1)] = set(re.findall(r"@([\w.]+)", m.group(0).split("{", 1)[1]))
    reach, grown = {name}, True
    while grown:
        more = {n for n, c in bodies.items() if n not in reach and c & reach}
        grown = bool(more)
        reach |= more
    return sorted(n for n in reach if re.match(r"t\d+_\d+$", n))


def extract(tools, src, dst, symbols, work):
    """The named functions and whatever they call."""
    lst = os.path.join(work, "extract.rsp")
    with open(lst, "w") as f:
        f.write("".join("--func=%s\n" % s for s in symbols))
    r = common.run([tools["extract"], "--recursive", "@" + lst, src, "-o", dst])
    if r.returncode:
        sys.exit("llvm-extract: %s" % r.stderr[:500])


def lower_rung(tools, plugin, rung, bc, work, state, detail, syms):
    cpu, bits, _ = RUNGS[rung]
    out = os.path.join(work, "low.bc")
    report = os.path.join(work, "report")
    cur = bc
    for attempt in range(6):
        shutil.rmtree(report, ignore_errors=True)
        os.makedirs(report)
        env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
        env["LLVM_DISABLE_SYMBOLIZATION"] = "1"
        r = common.run([tools["opt"], "-load-pass-plugin=" + plugin, "-passes=swarog-lower",
                        "-swarog-target-cpu=" + cpu, "-swarog-report=" + report, cur, "-o", out], env=env)
        if not r.returncode:
            break
        bad = {}
        for line in r.stderr.splitlines():
            m = DIAG.match(line)
            if m:
                s = refusal(m.group(3))
                if m.group(2) not in bad or ORDER.index(s) < ORDER.index(bad[m.group(2)][0]):
                    bad[m.group(2)] = (s, m.group(1), m.group(3))
        if not bad:
            bad = {s: ("crash", "", why) for s, why in
                   crashing(tools, plugin, cpu, cur, work, [s for s in syms if s not in state]).items()}
        if not bad:
            sys.exit("%s: the pass failed without naming a function: %s" % (rung, r.stderr[-2000:]))
        for sym, (s, intr, why) in bad.items():
            state[sym] = s
            detail[sym] = "%s: %s" % (intr, why) if intr else why
        nxt = os.path.join(work, "cut.bc")
        remove(tools, cur, nxt, bad, work)
        cur = nxt
    else:
        sys.exit("%s: the pass still refuses after removing what it named" % rung)
    actions = {}
    for name in os.listdir(report):
        for f in common.load(os.path.join(report, name))["functions"]:
            actions[f["name"]] = [(i["intrinsic"], i["action"]) for i in f["intrinsics"]]
    # llc names one function at a time
    cur = out
    triple = "i686-unknown-linux-gnu" if bits == 32 else "x86_64-unknown-linux-gnu"
    for attempt in range(1500):
        r = common.run([tools["llc"], "-mcpu=" + cpu, "-mtriple=" + triple, "-filetype=null", cur])
        if not r.returncode:
            break
        m = re.search(r"(?:[Ii]|o)n function:? '?@?([\w.]+)", r.stderr)
        if not m:
            sys.exit("%s: llc failed without naming a function: %s" % (rung, r.stderr[:2000]))
        name = m.group(1)
        bad = [name] if re.match(r"t\d+_\d+$", name) else callers(tools, cur, name, work)
        if not bad or all(x in state for x in bad):
            sys.exit("%s: llc fails in %s, which no remaining wrapper reaches" % (rung, name))
        err = re.search(r"(?:LLVM ERROR|error): ?(.*)", r.stderr)
        for sym in bad:
            state[sym] = "not-covered"
            detail[sym] = "llc cannot compile the lowered code: %s" % (err.group(1)[:80] if err else "?")
        # an out-of-line header function that fails must go with its callers
        drop = dict.fromkeys(bad)
        if name not in drop:
            drop[name] = None
        nxt = os.path.join(work, "cut2.bc")
        remove(tools, cur, nxt, drop, work)
        cur = nxt
    else:
        sys.exit("%s: too many llc failures" % rung)
    return actions


def remove(tools, src, dst, symbols, work):
    lst = os.path.join(work, "delete.rsp")
    with open(lst, "w") as f:
        f.write("".join("--func=%s\n" % s for s in symbols))
    r = common.run([tools["extract"], "--delete", "@" + lst, src, "-o", dst + ".tmp"])
    if r.returncode:
        sys.exit("llvm-extract: %s" % r.stderr[:500])
    os.replace(dst + ".tmp", dst)


def compute(tools, plugin, major, cat, rungs, work, names=None):
    """{name: {rung: (state, detail)}}, and the features of each rung."""
    os.makedirs(work, exist_ok=True)
    names = sorted(names or cat)
    units, syms = [], {}
    flat = []
    for i, n in enumerate(names):
        for j, imms in enumerate(representative(cat[n])):
            sym = "t%d_%d" % (i, j)
            syms[sym] = n
            flat.append((sym, n, imms))
    units = [flat[i:i + CHUNK] for i in range(0, len(flat), CHUNK)]
    rules = automagicon.for_llvm(automagicon.load(sorted(__import__("glob").glob(
        os.path.join(common.ROOT, "rules", "*.automagicon")))), major)
    helper_rules = [r for r in rules if "helpers" in r.get("replace", {})]
    compiled = {}
    inv = common.load(os.path.join(common.MATRIXDIR, "inventory.json"))
    sets_known = {k: set(v["chips"]) for k, v in inv["isa_sets"].items()}
    result = {n: {} for n in names}
    features = {}
    for rung in rungs:
        cpu, bits, rung_chip = RUNGS[rung]
        if bits not in compiled:
            compiled[bits] = front_end(tools["clang"], tools["opt"], work, cat, units, bits)
        files, missing = compiled[bits]
        feats, _cells, _na = support.list_cells(tools["opt"], plugin, cpu, bits)
        features[rung] = feats
        state = {s: "n/a" for s in missing}
        detail, actions = {}, {}
        for bc, syms_of in files:
            actions.update(lower_rung(tools, plugin, rung, bc, work, state, detail, syms_of))
        for sym, n, _ in flat:
            if sym in state:
                continue
            acts = actions.get(sym, [])
            kinds = {a for _, a in acts}
            lacks = [f for f in cat[n]["features"] if f not in feats]
            if any(a.startswith("lowered-optin") for a in kinds):
                state[sym] = "opt-in"
            elif "lowered" in kinds:
                low = [i for i, a in acts if a == "lowered"]
                helper = any((automagicon.classify(rules, i) or {}) in helper_rules for i in low)
                state[sym] = "helper" if helper else "lowered"
            elif not lacks:
                # no feature asked for, yet the instruction LLVM selects natively is one the CPU
                # lacks (_tzcnt_u64 is TZCNT): the rung gets generic code
                missing_set = not cat[n]["llvm"] and any(
                    s_ in sets_known and rung_chip not in sets_known[s_] for _, s_ in cat[n].get("instructions", []))
                state[sym] = "generic" if missing_set else "native"
            elif "native" in kinds and not lacks_base(cat[n], feats):
                state[sym] = "native"
            else:
                state[sym] = "generic"
        for sym, n, _ in flat:
            s = state[sym]
            old = result[n].get(rung)
            if old is None or ORDER.index(s) < ORDER.index(old[0]):
                result[n][rung] = (s, detail.get(sym, ""))
    return result, features


def lacks_base(entry, feats):
    return any(f not in feats for f in entry["features"])


def tools_of(llvm_bin, major):
    return {"clang": common.tool(llvm_bin, major, "clang"), "opt": common.tool(llvm_bin, major, "opt"),
            "llc": common.tool(llvm_bin, major, "llc"), "extract": common.tool(llvm_bin, major, "llvm-extract")}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    ap.add_argument("--plugin")
    ap.add_argument("--work")
    ap.add_argument("--merge", nargs="+", help="join the outputs of runs over different rungs")
    ap.add_argument("--patch", nargs="+", default=[],
                    help="with --merge: outputs over some intrinsics whose rows replace those merged")
    ap.add_argument("--rungs", default=",".join(RUNGS))
    ap.add_argument("--catalog")
    ap.add_argument("-o", "--output", required=True)
    a = ap.parse_args()
    if a.merge:
        merge(a.merge, a.output, a.patch)
        return
    if not a.plugin or not a.work:
        ap.error("--plugin and --work are required")
    common.limit()
    path = a.catalog or os.path.join(common.MATRIXDIR, "intrinsics-llvm%d.json" % a.llvm)
    cat = load_catalog(path)
    tools = tools_of(a.llvm_bin, a.llvm)
    rungs = a.rungs.split(",")
    # rungs whose CPU this LLVM does not know are left out, and said so
    known = []
    for r in rungs:
        cpu, bits, _ = RUNGS[r]
        p = common.run([tools["llc"], "-march=x86-64", "-mcpu=" + cpu, "-filetype=null", "/dev/null"])
        if "not a recognized processor" in p.stderr:
            print("rung %s: LLVM %d does not know %s" % (r, a.llvm, cpu))
        else:
            known.append(r)
    result, features = compute(tools, os.path.abspath(a.plugin), a.llvm, cat, known, a.work)
    reasons, rows = [], {}
    index = {}
    for n in sorted(result):
        codes, why = "", {}
        for r in known:
            s, d = result[n][r]
            codes += CODE[s]
            if d and s in ("refused", "not-covered", "opt-in", "crash"):
                d = re.sub(r" in function \w+", "", d)
                if d not in index:
                    index[d] = len(reasons)
                    reasons.append(d)
                why[r] = index[d]
        row = {"s": codes}
        if why:
            row["why"] = sorted(set(why.values()))
        rows[n] = row
    obj = {"format": "swarog-x86-states", "version": 0, "llvm": a.llvm, "codes": {v: k for k, v in CODE.items()},
           "rungs": [{"name": r, "cpu": RUNGS[r][0], "bits": RUNGS[r][1], "xed_chip": RUNGS[r][2]} for r in known],
           "reasons": reasons, "intrinsics": rows}
    with open(a.output, "w", encoding="utf-8") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    for i, r in enumerate(known):
        count = {}
        for row in rows.values():
            count[row["s"][i]] = count.get(row["s"][i], 0) + 1
        print(r, " ".join("%s=%d" % (obj["codes"][k], v) for k, v in sorted(count.items())))


def merge(files, output, patches=()):
    parts = [common.load(p) for p in files]
    for path in patches:
        patch = common.load(path)
        names = [r["name"] for r in patch["rungs"]]
        for part in parts:
            at = [names.index(r["name"]) for r in part["rungs"]]
            for n, row in patch["intrinsics"].items():
                why = []
                for k in row.get("why", []):
                    if patch["reasons"][k] not in part["reasons"]:
                        part["reasons"].append(patch["reasons"][k])
                    why.append(part["reasons"].index(patch["reasons"][k]))
                part["intrinsics"][n] = {"s": "".join(row["s"][j] for j in at), **({"why": why} if why else {})}
    reasons, index, rows = [], {}, {}
    # only the reasons that a row refers to are kept
    for name in parts[0]["intrinsics"]:
        codes, why = "", set()
        for part in parts:
            row = part["intrinsics"][name]
            codes += row["s"]
            for k in row.get("why", []):
                text = part["reasons"][k]
                if text not in index:
                    index[text] = len(reasons)
                    reasons.append(text)
                why.add(index[text])
        rows[name] = {"s": codes, **({"why": sorted(why)} if why else {})}
    obj = dict(parts[0], rungs=[r for p in parts for r in p["rungs"]], reasons=reasons, intrinsics=rows)
    with open(output, "w", encoding="utf-8") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    print("merged: %d rungs, %d intrinsics" % (len(obj["rungs"]), len(rows)))


def load_catalog(path):
    obj = common.load(path)
    cat = {}
    for n, row in obj["intrinsics"].items():
        cat[n] = dict(row, name=n, params=[{"type": t, "kind": k} for t, k in row["params"]])
    return cat


if __name__ == "__main__":
    main()
