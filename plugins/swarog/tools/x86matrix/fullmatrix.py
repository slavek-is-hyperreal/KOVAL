#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The full x86 compatibility matrix: instructions and intrinsics on every rung. No LLVM needed.

  fullmatrix.py render    write docs/stage5-matrix.md and matrix/x86/instructions-llvm18.json
  fullmatrix.py verify    the committed files agree with each other and with the support matrix

Inputs, all derived by programs (nothing typed): matrix/x86/inventory.json (XED),
intrinsics-llvm<N>.json (clang), states-llvm<N>.json (the pass and llc), tested-llvm<N>.json
(gentest.py) and matrix/llvm<N>.json (the support matrix).
"""
import argparse
import collections
import glob
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402

DOC = os.path.join(common.ROOT, "docs", "stage5-matrix.md")
# rungs shown in the tables (all rungs are in the JSON)
SHOWN = ["pentium-m-m32", "x86-64", "core2", "ivybridge", "haswell", "skylake-avx512", "sapphirerapids"]
COVERED = ("native", "lowered", "helper", "generic")


def path(name):
    return os.path.join(common.MATRIXDIR, name)


def majors():
    return sorted(int(re.search(r"llvm(\d+)", p).group(1)) for p in glob.glob(path("states-llvm*.json")))


def state_of(states, name, i):
    return states["codes"][states["intrinsics"][name]["s"][i]]


# ---- agreement with the support matrix --------------------------------------------------------
# What a C intrinsic may be, given what the support matrix says of the llvm.x86 intrinsics it calls.
ALLOWED = {
    "native": {"native", "generic"},
    "lowered": {"lowered", "helper"}, "helper": {"lowered", "helper"}, "untested": {"lowered", "helper"},
    "refused": {"refused", "not-covered"}, "opt-in": {"opt-in"}, "n/a": {"n/a"},
}
# refused and not-covered in terms of the support matrix's rule action
RANK = ("refused", "opt-in", "n/a", "untested", "lowered", "helper", "native")


def overload(rows, name):
    while name not in rows and "." in name:
        name = name.rsplit(".", 1)[0]
    return name if name in rows else None


# a refusal that depends on the value of an immediate: the support matrix has one cell per name
BY_IMMEDIATE = ("embedded rounding", "is reserved")
# where the support matrix is wrong and the finding is recorded (docs/stage5-generator.md)
DISAGREE = {}
# names that the FP16 functions share with float and double; the half forms have a rule of their own
# (llvm.fma.half) or none (conversions from integers), and the matrix has one cell for the name
SHARED_WITH_HALF = {"llvm.fma", "llvm.x86.avx512.sitofp.round", "llvm.x86.avx512.uitofp.round"}
# rules for generic IR apply only in functions compiled for the feature (docs/rules.md, "Generic IR")
GENERIC_NEEDS = {"llvm.fma": {"fma", "avx512f", "avx512fp16", "avx512vl"}}


def agreement(major, cat, states, exempt=None):
    """(problems, cells compared). A call sequence is as good as its worst intrinsic."""
    p = os.path.join(common.ROOT, "matrix", "llvm%d.json" % major)
    if not os.path.exists(p):
        return [], 0
    sup = common.load(p)
    rungs = [r["name"] for r in states["rungs"]]
    bad, compared = [], 0
    for name, e in cat["intrinsics"].items():
        called = [c for c in e["llvm"]
                  if not any(c.startswith(g) and not need & set(e["features"]) for g, need in GENERIC_NEEDS.items())]
        if len(called) != len(e["llvm"]):
            exempt["generic IR outside the rule's functions (FMA4)"] += len(sup["rungs"])
        rows = [overload(sup["intrinsics"], c) for c in called]
        rows = [r for r in rows if r]
        if not rows or len(rows) != len(called) or name not in states["intrinsics"]:
            continue
        for j, rung in enumerate(sup["rungs"]):
            if rung["name"] not in rungs:
                continue
            mine = state_of(states, name, rungs.index(rung["name"]))
            if mine == "crash":
                exempt["the pass crashes"] += 1
            if mine in ("n/a", "crash"):
                continue
            cells = [sup["intrinsics"][r]["states"][j] for r in rows]
            worst = min(cells, key=RANK.index)
            if worst == "n/a" and mine != "refused":
                # _rdrand64_step: the 32-bit header calls rdrand.32 twice, not the 64-bit intrinsic
                exempt["another call in 32-bit programs"] += 1
                continue
            compared += 1
            # a predicate immediate that the CPU lacks makes a native intrinsic lowered (cmpps)
            dependent = any(sup["intrinsics"][r].get("operand_dependent") for r in rows)
            why = " ".join(states["reasons"][k] for k in states["intrinsics"][name].get("why", []))
            if mine == "refused" and any(x in why for x in BY_IMMEDIATE):
                exempt["refused for some immediates only"] += 1
                continue
            # the probe's immediate (1: rounding down without _MM_FROUND_NO_EXC) is none the instruction has;
            # clang without SWARog stops there with the same message (_mm_mask3_fmsub_round_ss)
            if worst == "native" and mine == "not-covered" and all("Cannot select: intrinsic %" + r in why for r in rows):
                exempt["an immediate that LLVM itself cannot compile"] += 1
                continue
            if all((r, worst, mine) in DISAGREE for r in rows):
                exempt["recorded disagreement"] += 1
                continue
            half = "avx512fp16" in cat["intrinsics"][name]["features"]
            if half and mine not in ALLOWED[worst] and SHARED_WITH_HALF.intersection(rows):
                exempt["half form under a shared name"] += 1
                continue
            if mine not in ALLOWED[worst] and not (dependent and mine in ("lowered", "helper", "native")):
                bad.append("llvm%d %s on %s: %s, the support matrix says %s (%s)" % (
                    major, name, rung["name"], mine, worst, ",".join(rows)))
                continue
            if worst == "refused":
                actions = {sup["intrinsics"][r]["action"] for r, c in zip(rows, cells) if c == "refused"}
                want = "refused" if "error" in actions else "not-covered"
                if mine != want:
                    bad.append("llvm%d %s on %s: %s, the rule action %s means %s" % (
                        major, name, rung["name"], mine, sorted(actions), want))
    return bad, compared


# ---- instructions -----------------------------------------------------------------------------
def iclass_index(inv):
    out = collections.defaultdict(set)
    for s, v in inv["isa_sets"].items():
        for c in v["iclasses"]:
            out[c].add(s)
    return out


def instruction_key(inv, mnemonic, isa_set):
    """(isa set, iclass) of the inventory for a decoded instruction, or None."""
    s = inv["isa_sets"].get(isa_set)
    if not s:
        return None
    if mnemonic in s["iclasses"]:
        return isa_set, mnemonic
    near = [c for c in s["iclasses"] if c.startswith(mnemonic + "_")]
    return (isa_set, near[0]) if near else None


def mapping(inv, cat):
    """{(isa set, iclass): [intrinsics]} and the decoded instructions that are not in the inventory."""
    out, unknown = collections.defaultdict(list), set()
    for n, e in cat["intrinsics"].items():
        for mnemonic, isa_set in e.get("instructions", []):
            key = instruction_key(inv, mnemonic, isa_set)
            if key:
                out[key].append(n)
            else:
                unknown.add((mnemonic, isa_set))
    return out, unknown


# why an instruction has no intrinsic, by XED category
def unmapped_reason(category):
    c = set(category)
    if c & {"SYSTEM", "IO", "IOSTRINGOP", "INTERRUPT", "SYSCALL", "SYSRET", "VTX", "SMAP", "SGX", "TDX", "SEAM"}:
        return "system instruction"
    if c & {"COND_BR", "UNCOND_BR", "CALL", "RET", "PUSH", "POP", "NOP", "WIDENOP", "SEGOP", "STRINGOP"}:
        return "control flow, stack, string or segment: compiler only"
    if any(x.startswith("X87") or x in ("FCMOV", "MMX") for x in c):
        return "x87/MMX: no intrinsic used"
    return GENERIC_OR_ASM


GENERIC_OR_ASM = "no C intrinsic of this LLVM selects it (compiler selects it from generic IR, or assembly only)"
UNKNOWN_SET = "no C intrinsic of this LLVM selects anything of its ISA set (newer than this LLVM, or no intrinsics)"


def instruction_rows(inv, cat, states):
    """{'SET/ICLASS': {s: state codes, n: number of intrinsics}} and counts of the reasons."""
    maps, unknown = mapping(inv, cat)
    rungs = states["rungs"]
    chips = [set(c for c, v in inv["isa_sets"].items() if r["xed_chip"] in v["chips"]) for r in rungs]
    order = ("crash", "not-covered", "refused", "opt-in", "lowered", "helper", "generic", "native")
    rows, reasons = {}, collections.Counter()
    mapped_sets = {s for s, _ in maps}
    for s, v in inv["isa_sets"].items():
        for c in v["iclasses"]:
            names = maps.get((s, c), [])
            codes = ""
            for i, r in enumerate(rungs):
                if s in chips[i]:
                    codes += "N"
                    continue
                best = None
                # an instruction is reachable as well as its best intrinsic
                for n in names:
                    st = state_of(states, n, i)
                    if st in order and (best is None or order.index(st) > order.index(best)):
                        best = st
                codes += states_code(states, best or "none")
            rows["%s/%s" % (s, c)] = {"s": codes, "n": len(names)}
            if not names:
                why = unmapped_reason(v.get("iclass_category", {}).get(c, v["category"]))
                if why == GENERIC_OR_ASM and s not in mapped_sets:
                    why = UNKNOWN_SET
                rows["%s/%s" % (s, c)]["why"] = why
                reasons[why] += 1
    return rows, reasons, unknown


def states_code(states, state):
    if state == "none":
        return "x"
    return {v: k for k, v in states["codes"].items()}[state]


# ---- Markdown ---------------------------------------------------------------------------------
def table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    out += ["| " + " | ".join(str(x) for x in r) + " |" for r in rows]
    return out + [""]


def family_of(e):
    feats = [f for f in e["features"] if f not in ("evex512", "avx512vl")]
    if not feats and "avx512vl" in e["features"]:
        return "avx512vl"
    return "+".join(sorted(feats)) or "(baseline)"


def tested_of(major):
    p = path("tested-llvm%d.json" % major)
    return common.load(p) if os.path.exists(p) else None


def render_doc(inv, data):
    out = [
        "# Stage 5A: the full x86 compatibility matrix", "",
        "Generated by `tools/x86matrix/fullmatrix.py render`; do not edit. Method, sources and limits:",
        "[stage5-generator.md](stage5-generator.md). Data: `matrix/x86/`.", "",
        "Two levels. An **intrinsic** row is one C intrinsic of the clang headers; its state on a rung comes from",
        "running the pass and llc on a call of it. An **instruction** row is one XED instruction class of one ISA",
        "set; its state comes from the intrinsics for which LLVM selects it.", "",
        "| State | Meaning |", "|---|---|",
        "| native | The CPU has it. |",
        "| lowered / helper | A rule of the pass rewrites the `llvm.x86.*` call (helper: may link a bitcode helper). |",
        "| generic | The CPU lacks the feature, but clang emits only generic IR, which LLVM legalises. No SWARog rule. |",
        "| opt-in | Only with an opt-in key; not bit-exact. |",
        "| refused | A rule forbids it: the build fails. |",
        "| not covered | No lowering: the build fails. |",
        "| n/a | Cannot be written for this rung (64-bit forms on a 32-bit CPU). |",
        "| crash | The pass is broken on the call: `opt`, which verifies, aborts on its output. A bug. Under `clang -fpass-plugin`, which does not verify, the build may still succeed, **with wrong results** ([stage5-generator.md](stage5-generator.md), findings). |", "",
        "**Accepted is not the same as correct.** The tables of states say what the build does. Equality of",
        "results is in the section \"Tested\", and only there.", "",
    ]
    out += ["## Inventory (XED %s, commit %s)" % (inv["source"]["tag"], inv["source"]["commit"][:12]), "",
            "%d ISA sets, %d instruction classes, %d chips. AMD-only ISA sets that XED knows: %s." % (
                len(inv["isa_sets"]), len({c for v in inv["isa_sets"].values() for c in v["iclasses"]}),
                len(inv["chips"]), ", ".join(k for k, v in inv["isa_sets"].items() if v["amd_only"])), ""]
    gen = collections.OrderedDict()
    for s, v in inv["isa_sets"].items():
        g = v["first_intel_core"] or ("Atom line only" if v["first_intel_atom"] else "not in an Intel core chip")
        x = gen.setdefault(g, [0, 0])
        x[0] += 1
        x[1] += len(v["iclasses"])
    import xed_inventory
    order = xed_inventory.INTEL_LINE + ["Atom line only", "not in an Intel core chip"]
    out += table(["First Intel core chip", "ISA sets", "instruction classes"],
                 [[g, *gen[g]] for g in order if g in gen])
    for major, (cat, states) in data.items():
        rungs = [r["name"] for r in states["rungs"]]
        shown = [r for r in SHOWN if r in rungs]
        idx = [rungs.index(r) for r in shown]
        out += ["## LLVM %d: intrinsics" % major, "",
                "%d C intrinsics that can be called (%d of them clang macros with immediates or not); %d names of"
                " the headers could not be called (`dropped` in the catalogue)." % (
                    len(cat["intrinsics"]), sum(1 for e in cat["intrinsics"].values() if e.get("macro")),
                    len(cat["dropped"])), ""]
        names = sorted(states["intrinsics"])
        rows = []
        for r, i in zip(shown, idx):
            c = collections.Counter(state_of(states, n, i) for n in names)
            callable_ = len(names) - c["n/a"]
            cov = sum(c[s] for s in COVERED)
            rows.append([r, c["native"], c["lowered"], c["helper"], c["generic"], c["opt-in"], c["refused"], c["crash"],
                         c["not-covered"], c["n/a"], "%.1f%%" % (100.0 * cov / max(1, callable_))])
        out += table(["rung", "native", "lowered", "helper", "generic", "opt-in", "refused", "crash", "not covered", "n/a",
                      "builds"], rows)
        out += ["\"builds\": share of the callable intrinsics that a program for the rung can use (native, lowered,",
                "helper or generic). It says nothing about results.", "",
                "### By required feature", "",
                "Cells: builds / callable (of which through a SWARog rule, `rule`, or generic IR, `ir`).", ""]
        fam = collections.defaultdict(list)
        for n in names:
            fam[family_of(cat["intrinsics"][n])].append(n)
        rows = []
        for f, ns in sorted(fam.items()):
            row = [f.replace("|", "\\|"), len(ns)]
            for i in idx:
                c = collections.Counter(state_of(states, n, i) for n in ns)
                total = len(ns) - c["n/a"]
                ok = sum(c[s] for s in COVERED)
                detail = []
                if c["lowered"] + c["helper"]:
                    detail.append("rule %d" % (c["lowered"] + c["helper"]))
                if c["generic"]:
                    detail.append("ir %d" % c["generic"])
                if not total:
                    row.append("n/a")
                elif ok == total and c["native"] == total:
                    row.append("native")
                else:
                    row.append("%d/%d%s" % (ok, total, " (%s)" % ", ".join(detail) if detail else ""))
            rows.append(row)
        out += table(["features", "intrinsics", *shown], rows)
        rust = common.load(path("rust-names.json"))
        same = sum(1 for n in cat["intrinsics"] if n in rust["names"])
        out += ["Rust: `core::arch` of rustc %s has a function of the same name for %d of the %d intrinsics "
                "(names only; not tested here)." % (rust["rustc"], same, len(cat["intrinsics"])), ""]
        rows_i, reasons, unknown = instruction_rows(inv, cat, states)
        out += ["## LLVM %d: instructions by XED extension" % major, "",
                "Cells: native/through intrinsics/**missing** where \"missing\" is: some intrinsic selects the",
                "instruction but none builds on the rung, plus the instructions that no intrinsic selects.", ""]
        ext = collections.defaultdict(list)
        for key in rows_i:
            s = key.split("/")[0]
            ext[inv["isa_sets"][s]["extension"][0]].append(key)
        rows = []
        for e, keys in sorted(ext.items()):
            row = [e, len(keys), sum(1 for k in keys if rows_i[k]["n"])]
            for i in idx:
                c = collections.Counter(states["codes"].get(rows_i[k]["s"][i], "none") for k in keys)
                if c["native"] == len(keys):
                    row.append("native")
                else:
                    low = c["lowered"] + c["helper"] + c["generic"]
                    row.append("%d/%d/%d" % (c["native"], low, len(keys) - c["native"] - low))
            rows.append(row)
        out += table(["extension", "instructions", "with an intrinsic", *shown], rows)
        out += ["Instructions with no intrinsic, by reason:", ""]
        out += table(["reason", "instructions"], sorted(reasons.items(), key=lambda x: -x[1]))
        if unknown:
            out += ["Decoded mnemonics with no inventory entry (%d): %s" % (
                len(unknown), ", ".join(sorted("%s (%s)" % u for u in unknown))[:1500]), ""]
        llvm_reached = {c for e in cat["intrinsics"].values() for c in e["llvm"]}
        sup = os.path.join(common.ROOT, "matrix", "llvm%d.json" % major)
        if os.path.exists(sup):
            rows_ = common.load(sup)["intrinsics"]
            reached = {overload(rows_, c) for c in llvm_reached}
            missing = sorted(set(rows_) - reached)
            out += ["`llvm.x86.*` intrinsics of the support matrix that no C intrinsic reaches: %d of %d "
                    "(list: `unreached` in `matrix/x86/instructions-llvm%d.json`)." % (
                        len(missing), len(rows_), major), ""]
    out += tested_section(data)
    return "\n".join(out) + "\n"


RESULTS = ["ok", "mismatch", "mismatch-mxcsr", "crash", "build-failed", "oracle-unstable", "no-oracle",
           "refused", "unsupported", "skipped", "n/a"]


def tested_section(data):
    out = ["## Tested", "",
           "Intrinsics that the pass rewrites (`lowered`, `helper`) or LLVM legalises (`generic`), run by",
           "`tools/x86matrix/gentest.py` and compared bit for bit with the native result. \"ok\" means equal on the",
           "generated inputs (samples), not for all inputs. `mismatch-mxcsr`: equal under the default MXCSR, different",
           "under another rounding or denormal mode; for `generic` rows LLVM assumes the default mode, so such a",
           "difference is not a SWARog rule. `not run` is what is claimed and was not tested.",
           "Intrinsics in the state `crash` are not claimed and are not in these counts.", ""]
    for major, (cat, states) in data.items():
        t = tested_of(major)
        if not t:
            out += ["LLVM %d: not run." % major, ""]
            continue
        rungs = [r["name"] for r in states["rungs"]]
        rows = []
        for rung, res in t["rungs"].items():
            i = rungs.index(rung)
            for origin, group in (("lowered, helper", ("lowered", "helper")), ("generic", ("generic",))):
                claimed = [n for n in states["intrinsics"] if state_of(states, n, i) in group]
                c = collections.Counter(res[n]["r"] for n in claimed if n in res)
                rows.append([rung, origin, len(claimed), *[c[k] for k in RESULTS],
                             sum(1 for n in claimed if n not in res)])
        out += ["LLVM %d (%s):" % (major, t["note"]), ""]
        out += table(["rung", "origin", "claimed", *RESULTS, "not run"], rows)
        bad = collections.defaultdict(list)
        for rung, res in t["rungs"].items():
            for n, row in res.items():
                if row["r"] in ("mismatch", "mismatch-mxcsr", "crash"):
                    bad[(row["r"], row.get("origin", "?"), n)].append(rung)
        if bad:
            out += ["Differences (reproducer of each in `matrix/x86/tested-llvm%d.json`):" % major, ""]
            out += table(["result", "origin", "intrinsic", "rungs", "NaN only", "MXCSR modes"], [
                [r, states["codes"].get(o, o), "`%s`" % n, ", ".join(rs),
                 "yes" if t["rungs"][rs[0]][n].get("case", {}).get("nan_only") else "",
                 " ".join(map(str, t["rungs"][rs[0]][n].get("modes", [])))]
                for (r, o, n), rs in sorted(bad.items())])
    return out


def load_all():
    inv = common.load(path("inventory.json"))
    data = {m: (common.load(path("intrinsics-llvm%d.json" % m)), common.load(path("states-llvm%d.json" % m)))
            for m in majors()}
    return inv, data


def instructions_json(inv, major, cat, states):
    rows, _, _ = instruction_rows(inv, cat, states)
    maps, _ = mapping(inv, cat)
    sup = os.path.join(common.ROOT, "matrix", "llvm%d.json" % major)
    unreached = []
    if os.path.exists(sup):
        srows = common.load(sup)["intrinsics"]
        reached = {overload(srows, c) for e in cat["intrinsics"].values() for c in e["llvm"]}
        unreached = sorted(set(srows) - reached)
    for k, v in rows.items():
        s, c = k.split("/")
        names = sorted(maps.get((s, c), []))
        if names:
            v["intrinsics"] = names[:4]
    obj = {"format": "swarog-x86-instructions", "version": 0, "llvm": major,
           "codes": dict(states["codes"], x="no intrinsic"), "rungs": [r["name"] for r in states["rungs"]],
           "unreached": unreached, "instructions": rows}
    return common.dump_lines(obj, "instructions")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["render", "verify", "collect"])
    ap.add_argument("results", nargs="*", help="collect: --result files of gentest.py")
    ap.add_argument("--llvm", type=int)
    ap.add_argument("--note", default="")
    a = ap.parse_args()
    if a.command == "collect":
        rungs = {}
        for p in a.results:
            for rung, rows in common.load(p).items():
                rungs.setdefault(rung, {}).update(
                    {n: {k: v for k, v in row.items() if k not in ("tag", "index")} for n, row in rows.items()})
        obj = {"format": "swarog-x86-tested", "version": 0, "llvm": a.llvm, "note": a.note}
        out = ["{"] + [" %s: %s," % (json.dumps(k), json.dumps(v)) for k, v in obj.items()] + [' "rungs": {']
        out.append(",\n".join("  %s: {\n%s\n  }" % (json.dumps(r), ",\n".join(
            "   %s: %s" % (json.dumps(n), json.dumps(v, separators=(",", ":"), sort_keys=True))
            for n, v in sorted(rows.items()))) for r, rows in rungs.items()))
        with open(path("tested-llvm%d.json" % a.llvm), "w") as f:
            f.write("\n".join(out) + "\n }\n}\n")
        return
    inv, data = load_all()
    files = {DOC: render_doc(inv, data)}
    for m, (cat, states) in data.items():
        files[path("instructions-llvm%d.json" % m)] = instructions_json(inv, m, cat, states)
    if a.command == "render":
        for p, text in files.items():
            with open(p, "w", encoding="utf-8") as f:
                f.write(text)
        return
    bad = []
    for p, text in files.items():
        if not os.path.exists(p) or open(p, encoding="utf-8").read() != text:
            bad.append("%s is not what the data gives: fullmatrix.py render" % os.path.relpath(p, common.ROOT))
    total, exempt = 0, collections.Counter()
    for m, (cat, states) in data.items():
        if set(states["intrinsics"]) != set(cat["intrinsics"]):
            bad.append("states-llvm%d.json and the catalogue list different intrinsics" % m)
        problems, n = agreement(m, cat, states, exempt)
        bad += problems
        total += n
    for line in bad[:40]:
        print(line)
    print("%d problems; %d cells compared with the support matrix, LLVM %s" % (
        len(bad), total, ",".join(map(str, data))))
    print("not compared or excused (cells): %s" % ", ".join("%s %d" % kv for kv in sorted(exempt.items())))
    sys.exit(1 if bad or not total else 0)


if __name__ == "__main__":
    main()
