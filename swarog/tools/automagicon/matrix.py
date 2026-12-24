#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Support matrix of SWARog: intrinsic x rung x LLVM major (docs/rules.md, "Support matrix").

  matrix.py check  --llvm <major> --opt <opt> --plugin <so> [--evidence <dir> [--no-sde]]
      the committed matrix must be what this build and its test runs give
  matrix.py update (same arguments, with evidence)
      write matrix/llvm<major>.json and docs/support-matrix.md
  matrix.py render
      write docs/support-matrix.md from the committed JSON files (after a merge)
  matrix.py verify
      no LLVM: the committed files agree with the rule files and with each other
  matrix.py drift  --llvm <major> --names <file>
      intrinsics that are new or gone in an LLVM, compared with the rules. <file> is the output of
      'opt -swarog-list-cells' or of 'llvm-tblgen -gen-intrinsic-enums [-intrinsic-prefix=x86]'

Nothing in the matrix is typed by hand. The names, the feature set of a rung and the decision per
cell come from the pass (-swarog-list-cells), the rungs and the evidence from the equivalence tests
(<evidence>/<group>.<test>, written by group_equiv of test/run-tests.sh), the rest from rules/.
Python standard library only.
"""
import argparse
import glob
import hashlib
import json
import os
import re
import resource
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import automagicon  # noqa: E402

RuleError = automagicon.RuleError
REWRITTEN = ("lowered", "helper", "untested")
STATES = ("native", "lowered", "helper", "untested", "n/a", "opt-in", "refused", "not in this LLVM")


# ---- evidence of the equivalence tests ----------------------------------------------------
def read_evidence(directory, plugin, sde):
    """{test: {config: {cpu, bits, flags, run, env, passed, calls}}}; refuses old evidence."""
    out = {}
    plugin_sha = sha256(plugin)
    for path in sorted(glob.glob(os.path.join(directory, "*.*"))):
        test = os.path.basename(path).replace(".", "/", 1)
        configs = out[test] = {}
        with open(path, encoding="utf-8") as f:
            for line in f:
                k, *v = line.rstrip("\n").split("\t")
                if k == "made":
                    src = os.path.join(ROOT, "test", v[1])
                    if v[0] != plugin_sha or not os.path.exists(src) or sha256(src) != v[2]:
                        raise RuleError("the evidence of %s is from another plugin or test source: run the "
                                        "equivalence groups first" % test)
                elif k == "rung":
                    name, cpu, flags, run = v
                    configs[name] = {"cpu": cpu, "bits": 32 if "-m32" in flags.split() else 64, "flags": flags,
                                     "run": run, "env": "", "passed": None, "calls": set()}
                elif k == "env":
                    configs[v[0]]["env"] = v[1]
                elif k == "result":
                    configs[v[0]]["passed"] = v[1] == "pass"
                elif k == "call":
                    configs[v[0]]["calls"].add((v[1], v[2]))
        for name, c in configs.items():
            if sde and c["passed"] is None:
                raise RuleError("the evidence of %s is incomplete (no result for %s): run the test again" % (test, name))
    return out


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def rung_name(cpu, bits):
    return cpu + ("-m32" if bits == 32 else "")


# ---- listing of the pass ------------------------------------------------------------------
def parse_cells(text, probes=None):
    """Output of -swarog-list-cells: (features, {name: (rule, spec, decision)}); the probe IR of a
    32-bit listing goes into probes {name: [IR]}."""
    features, cells = None, {}
    for line in text.splitlines():
        w = line.split(" ")
        if w[0] == "swarog-target:":
            features = w[2].split(",") if w[2] else []
        elif w[0] == "swarog-cell:":
            cells[w[1]] = (w[2], "" if w[3] == "-" else w[3], w[4])
        elif w[0] == "swarog-probe:" and probes is not None:
            probes.setdefault(w[1], []).append(line.split(" ", 3)[3].replace("\\n", "\n"))
    return features, cells


def selects(argv):
    """Does llc compile this? Limited, because some versions do not fail but loop and take all memory:
    llc 20 to 23 do so on the 64-bit rdrand for a 32-bit target (older ones crash; it stopped CI runners)."""
    def limit():
        resource.setrlimit(resource.RLIMIT_AS, (2 << 30, 2 << 30))
        # 1, not 0: with a core_pattern that is a pipe, 0 still writes a dump
        hard = resource.getrlimit(resource.RLIMIT_CORE)[1]
        resource.setrlimit(resource.RLIMIT_CORE, (1 if hard else 0, hard))
    try:
        return subprocess.run(argv, capture_output=True, preexec_fn=limit, timeout=60).returncode == 0
    except subprocess.TimeoutExpired:
        return False


def uncallable(llc, cells, probes):
    """Intrinsics that llc cannot select for a 32-bit target even with every feature of their spec
    (64-bit integer forms such as bmi.bextr.64): no 32-bit program can call them."""
    out = set()
    with tempfile.TemporaryDirectory() as d:
        for name, irs in sorted(probes.items()):
            alts = cells[name][1].split("|")
            ok = False
            for k, ir in enumerate(irs):
                path = os.path.join(d, "%d.ll" % k)
                with open(path, "w", encoding="utf-8") as f:
                    f.write(ir)
                for alt in alts:
                    # a rule for an MMX form names only its other feature (ssse3); llc needs both
                    attrs = ",".join("+" + a for a in ["mmx", *alt.split("+")] if a)
                    if selects([llc, "-mtriple=i686-unknown-linux-gnu", "-mattr=" + attrs, "-filetype=null", path]):
                        ok = True
                        break
                if ok:
                    break
            if not ok:
                out.add(name)
    return out


def list_cells(opt, plugin, cpu, bits):
    triple = "i386-unknown-linux-gnu" if bits == 32 else "x86_64-unknown-linux-gnu"
    with tempfile.NamedTemporaryFile("w", suffix=".ll") as f:
        f.write('target triple = "%s"\n' % triple)
        f.flush()
        env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
        r = subprocess.run([opt, "-load-pass-plugin=" + plugin, "-passes=swarog-lower", "-swarog-list-cells",
                            "-swarog-target-cpu=" + cpu, "-disable-output", f.name],
                           capture_output=True, text=True, env=env)
    probes = {}
    features, cells = parse_cells(r.stderr, probes)
    if r.returncode or features is None or not cells:
        raise RuleError("the listing for %s failed: %s" % (cpu, r.stderr[:500]))
    if bits == 32 and not probes:
        raise RuleError("the 32-bit listing for %s has no probes" % cpu)
    return features, cells, uncallable(os.path.join(os.path.dirname(opt), "llc"), cells, probes)


# ---- one LLVM major ------------------------------------------------------------------------
def overload_row(cells, name):
    """The row of a called intrinsic: its own name, or the overloaded name it is a type of."""
    while name not in cells and "." in name:
        name = name.rsplit(".", 1)[0]
    return name if name in cells else None


def build(rules, major, version, listing, evidence, tests):
    """The matrix of one LLVM major. listing: {(cpu, bits): (features, cells)}; the evidence may
    be without results."""
    by_id = {r["id"]: r for r in automagicon.for_llvm(rules, major)}
    # weakest first, so that a row reads from lowered to native
    rungs = sorted(listing, key=lambda r: (r[1], len(listing[r][0]), r[0]))
    na = {r: listing[r][2] if len(listing[r]) > 2 else set() for r in rungs}
    cells = {r: listing[r][1] for r in rungs}
    names = sorted(set().union(*cells.values()))
    if any(set(c) != set(names) for c in cells.values()):
        raise RuleError("the rungs list different intrinsics")

    # proof[rung][name][test] = configurations that lowered the call and matched the oracle
    proof = {r: {} for r in rungs}
    types = {r: {} for r in rungs}
    for test, configs in evidence.items():
        for conf, c in configs.items():
            # SWAROG_LOWER_ALL only adds lowered calls; any other setting is not the default lowering
            if not c["passed"] or c["env"] not in ("", "SWAROG_LOWER_ALL=1"):
                continue
            r = c["cpu"], c["bits"]
            for called, action in c["calls"]:
                name = overload_row(cells[r], called)
                if action == "lowered" and name:
                    proof[r].setdefault(name, {}).setdefault(test, set()).add(conf)
                    if name != called:
                        types[r].setdefault(name, set()).add(called[len(name) + 1:])
    rows = {}
    for n in names:
        rule_id, spec, _ = cells[rungs[0]][n]
        rule = by_id.get(rule_id)
        if (rule or {"id": "-"})["id"] != (automagicon.classify(by_id.values(), n) or {"id": "-"})["id"]:
            raise RuleError("%s: the plugin was built from other rule files (its rule is %s)" % (n, rule_id))
        row = {"rule": rule_id, "action": rule["action"] if rule else "none", "requires": spec, "states": []}
        proven, seen = [], []
        for r in rungs:
            decision = cells[r][n][2]
            state = {"native": "native", "opt-in": "opt-in"}.get(decision, "refused")
            tests_here = {}
            if decision in ("lower", "operand"):
                tests_here = {t: sorted(c) for t, c in sorted(proof[r].get(n, {}).items()) if t in rule["oracle"]}
                state = rewritten(rule) if tests_here else "n/a" if n in na[r] else "untested"
            row["states"].append(state)
            proven.append(tests_here)
            seen.append(sorted(types[r].get(n, ())) if tests_here else [])
        if rule and "requires_operand" in rule:
            row["operand_dependent"] = True
        if rule and "opt_in" in rule:
            row["opt_in"] = rule["opt_in"]["key"]
        if rule and "oracle" in rule:
            row["oracle"] = rule["oracle"]
            row["evidence"] = proven
            if any(seen):
                row["overloads"] = seen
        rows[n] = row
    return {
        "format": "swarog-matrix", "version": 0, "llvm": major, "llvm_version": version,
        "rungs": [{"name": rung_name(*r), "cpu": r[0], "bits": r[1], "features": listing[r][0]} for r in rungs],
        "tests": tests,
        "intrinsics": rows,
    }


def rewritten(rule):
    return "helper" if "helpers" in rule["replace"] else "lowered"


def plan(evidence):
    """The 'tests' object of the matrix and the rungs, from the evidence files."""
    tests = {t: {n: {"rung": rung_name(c["cpu"], c["bits"]), "flags": c["flags"], "run": c["run"]}
                 for n, c in configs.items()} for t, configs in sorted(evidence.items())}
    return tests, {(c["cpu"], c["bits"]) for configs in evidence.values() for c in configs.values()}


# ---- files -----------------------------------------------------------------------------------
def json_path(major):
    return os.path.join(ROOT, "matrix", "llvm%d.json" % major)


MARKDOWN = os.path.join(ROOT, "docs", "support-matrix.md")


def dump(m):
    """JSON with one line per intrinsic, so that a change of one rule changes only its lines."""
    def line(v):
        return json.dumps(v, separators=(", ", ": "))
    out = ["{"]
    for k in ("format", "version", "llvm", "llvm_version"):
        out.append(" %s: %s," % (line(k), line(m[k])))
    out += [' "rungs": [', ",\n".join("  " + line(r) for r in m["rungs"]), " ],"]
    for k, end in (("tests", ","), ("intrinsics", "")):
        out += [" %s: {" % line(k), ",\n".join("  %s: %s" % (line(n), line(v)) for n, v in m[k].items()), " }" + end]
    return "\n".join(out) + "\n}\n"


def committed():
    ms = []
    for p in glob.glob(json_path(0).replace("llvm0", "llvm*")):
        with open(p, encoding="utf-8") as f:
            ms.append(json.load(f))
    return sorted(ms, key=lambda m: m["llvm"])


# ---- Markdown -----------------------------------------------------------------------------------
def render(rules, matrices):
    if not matrices:
        raise RuleError("no committed matrix")
    files = {r["id"]: os.path.basename(r["where"].split(": ")[0]).split(".")[0] for r in rules}
    requires = {r["id"]: r["requires"] or "(always)" for r in rules}
    majors = [m["llvm"] for m in matrices]
    rungs = [r["name"] for r in matrices[-1]["rungs"]]
    if any([r["name"] for r in m["rungs"]] != rungs for m in matrices):
        raise RuleError("the LLVM majors have different rungs: update all of them")
    states = {}   # (major, name, rung) -> state
    info = {}     # name -> (file, requires)
    for m in matrices:
        for n, row in m["intrinsics"].items():
            for r, s in zip(rungs, row["states"]):
                states[m["llvm"], n, r] = s
            info[n] = (files.get(row["rule"], "-"), requires.get(row["rule"], "-"))
    names = sorted(info)

    def cell(ns, major, rung):
        count = dict.fromkeys(STATES, 0)
        for n in ns:
            count[states.get((major, n, rung), STATES[-1])] += 1
        return count

    def text(count, absent=False):
        return ", ".join("%s %d" % (s, c) for s, c in count.items() if c and (absent or s != STATES[-1])) or "-"

    out = [
        "# SWARog support matrix", "",
        "Generated by `tools/automagicon/matrix.py`. Do not edit: see [rules.md](rules.md), \"Support matrix\".",
        "Every intrinsic, with the rule and the tests of each cell: `matrix/llvm<major>.json`.", "",
        "One cell is one x86 intrinsic on one rung (target CPU) in one LLVM major. The rungs are the CPUs of",
        "the equivalence tests.", "",
        "| State | Meaning |", "|---|---|",
        "| native | The CPU has the instruction, and the pass keeps it. SWARog does not test these. |",
        "| lowered | The pass replaces it, and an equivalence test proves it on this rung and LLVM (below). |",
        "| helper | As lowered, and the rule names a bitcode helper ([helpers.md](helpers.md)). Whether a call uses it depends on its type and target: the FMA helpers serve `double`, and `float` without SSE2. |",
        "| untested | The pass replaces it, but no equivalence test proves it on this rung. |",
        "| n/a | The pass would replace it, but no program for this rung can call it: LLVM cannot compile it for a 32-bit target even with the features it requires (64-bit integer forms such as `bmi.bextr.64`). |",
        "| opt-in | Refused, unless the user accepts a weaker replacement by its key. Never bit-exact, so never called tested. |",
        "| refused | The build fails: no lowering exists, or a rule forbids one. |", "",
        "**What \"lowered\" proves.** A test that the rule names as its oracle was compiled for the rung; the pass",
        "reported that it lowered this intrinsic in that program; and the whole output of the program was equal to",
        "the output of the test's oracle: the native instructions under Intel SDE (`float512` and `mem512` tests use",
        "the processor itself when it has AVX-512), a C reference for TBM and the FMA3 instructions for FMA4.",
        "The call and its lowering are known per intrinsic",
        "and rung. The result is known per program and rung: a test line is not assigned to an intrinsic, and the",
        "report does not show that a call was executed. Inputs are samples (random and edge values), and the",
        "immediate operands are those in the test. Where a rule depends on an immediate (`operand_dependent` in the",
        "JSON: `cmpps` with predicate 8 to 31), \"lowered\" is about the immediates that need it. In overloaded",
        "intrinsics (`llvm.fma`), the JSON lists the tested types.", "",
        "## Totals", "",
    ]
    out += ["| LLVM | Rung | " + " | ".join(s for s in STATES[:-1]) + " | all |", "|---|---" + "|---:" * len(STATES) + "|"]
    for m in majors:
        for r in rungs:
            c = cell(names, m, r)
            total = sum(v for k, v in c.items() if k != STATES[-1])
            out.append("| %d | %s | %s | %d |" % (m, r, " | ".join(str(c[s]) for s in STATES[:-1]), total))
    out += ["", "Intrinsics that only some of these LLVM majors have:", "",
            "| LLVM | intrinsics | not in this LLVM |", "|---|---:|---:|"]
    for m in majors:
        absent = cell(names, m, rungs[0])[STATES[-1]]
        out.append("| %d | %d | %d |" % (m, len(names) - absent, absent))
    out += ["", "## By family", "",
            "A family is the feature that its rules require (without the AVX512VL part of the 128 and 256-bit",
            "forms). LLVM majors with the same numbers share a row.", "",
            "| Rules | Requires | LLVM | " + " | ".join(rungs) + " |", "|---|---|---" + "|---" * len(rungs) + "|"]
    uniform = {}
    for fam in sorted(set(info.values())):
        ns = [n for n in names if info[n] == fam]
        rows = {}
        for m in majors:
            row = tuple(text(cell(ns, m, r)) for r in rungs)
            rows.setdefault(row, []).append(str(m))
        for row, ms in rows.items():
            spec, ms = "`%s`" % fam[1].replace("|", "\\|"), ", ".join(ms)
            if len(set(row)) == 1 and " " in row[0] and "," not in row[0]:
                state, count = row[0].rsplit(" ", 1)
                uniform.setdefault((state, ms), []).append("%s %s" % (spec, count))
            elif set(row) != {"-"}:
                out.append("| %s | %s | %s | %s |" % (fam[0], spec, ms, " | ".join(row)))
    out += ["", "Families with one state on every rung:", "", "| State | LLVM | Requires, with the number of intrinsics |", "|---|---|---|"]
    out += ["| %s | %s | %s |" % (state, ms, ", ".join(v)) for (state, ms), v in sorted(uniform.items())]
    for state, title, note in (
            ("untested", "Untested cells", ""),
            ("opt-in", "Opt-in cells", "")):
        groups = {}
        for n in names:
            where = {}
            for m in majors:
                rs = ", ".join(r for r in rungs if states.get((m, n, r)) == state)
                if rs:
                    where.setdefault(rs, []).append(str(m))
            for rs, ms in where.items():
                groups.setdefault((info[n][1], rs, ", ".join(ms)), []).append("`%s`" % n.replace("llvm.x86.", "", 1))
        out += ["", "## " + title, ""] + ([note, ""] if note else [])
        out += ["Names are without `llvm.x86.`.", "", "| Requires | Rungs | LLVM | Intrinsics |", "|---|---|---|---|"]
        out += ["| `%s` | %s | %s | %s |" % (*k, " ".join(v)) for k, v in sorted(groups.items())]
    return "\n".join(out) + "\n"


# ---- checks ----------------------------------------------------------------------------------------
def verify(rules, matrices, markdown):
    """The committed files against the rule files, without LLVM. Returns a list of problems."""
    bad = []
    for m in matrices:
        active = automagicon.for_llvm(rules, m["llvm"])
        where = "llvm%d.json: " % m["llvm"]
        for n, row in m["intrinsics"].items():
            r = automagicon.classify(active, n)
            want = {"rule": r["id"], "action": r["action"], "oracle": r.get("oracle"),
                    "opt_in": r.get("opt_in", {}).get("key")} if r else {"rule": "-"}
            for k, v in want.items():
                if row.get(k) != v:
                    bad.append("%s%s: %s is %s, the rule files say %s" % (where, n, k, row.get(k), v))
            if r and row["requires"] not in (r["requires"], r.get("requires_narrow")):
                bad.append("%s%s: requires '%s' is not in rule %s" % (where, n, row["requires"], r["id"]))
            for rung, state, tests in zip(m["rungs"], row["states"], row.get("evidence", [{}] * len(row["states"]))):
                cell = "%s%s on %s: " % (where, n, rung["name"])
                if (state in ("lowered", "helper")) != bool(tests) or (tests and state != rewritten(r)):
                    bad.append(cell + "state %s does not match its evidence" % state)
                for t, confs in tests.items():
                    if t not in r.get("oracle", []) or any(
                            m["tests"].get(t, {}).get(c, {}).get("rung") != rung["name"] for c in confs):
                        bad.append(cell + "evidence %s is not a rung of an oracle" % t)
    if not bad and markdown != render(rules, matrices):
        bad.append("docs/support-matrix.md is not what the JSON files give")
    return bad


def without_results(m):
    """For a run without SDE: what does not depend on test results."""
    rows = {n: dict(row, states=["untested" if s in REWRITTEN else s for s in row["states"]],
                    evidence=None, overloads=None) for n, row in m["intrinsics"].items()}
    return dict(m, intrinsics=rows)


def differences(old, new):
    for k in ("rungs", "tests"):
        if old[k] != new[k]:
            yield "%s differ" % k
    a, b = old["intrinsics"], new["intrinsics"]
    for n in sorted(a.keys() | b.keys()):
        if n not in b:
            yield "%s: gone" % n
        elif n not in a:
            yield "%s: new" % n
        elif a[n] != b[n]:
            ks = [k for k in sorted(a[n].keys() | b[n].keys()) if a[n].get(k) != b[n].get(k)]
            yield "%s: %s" % (n, "; ".join("%s: committed %s, now %s" % (
                k, json.dumps(a[n].get(k)), json.dumps(b[n].get(k))) for k in ks))


def drift(rules, major, names, reference):
    """Compares the x86 intrinsics of an LLVM with the rules. Returns (report lines, problem count)."""
    active = automagicon.for_llvm(rules, major)
    x86 = {n for n in names if n.startswith("llvm.x86.")}
    out, problems = [], 0
    if reference:
        # rows for single overloads are not intrinsics of their own
        old = {n for n in reference["intrinsics"] if n.startswith("llvm.x86.")}
        old = {n for n in old if overload_row(old - {n}, n) is None or n in x86}
        new = {}
        for n in sorted(x86 - old):
            r = automagicon.classify(active, n)
            new.setdefault(r["id"] if r else None, []).append(n)
        gone = sorted(old - x86)
        out.append("LLVM %d has %d x86 intrinsics; compared with LLVM %d: %d new, %d gone"
                   % (major, len(x86), reference["llvm"], len(x86 - old), len(gone)))
        out += ["gone: " + n for n in gone]
        by_id = {r["id"]: r for r in active}
        for i, ns in sorted((i, ns) for i, ns in new.items() if i):
            out.append("new, taken by rule %s (%s, requires %s; check that it fits): %s"
                       % (i, by_id[i]["action"], by_id[i]["requires"] or "nothing", " ".join(ns)))
    decided = {}
    for n in x86:
        decided[n] = automagicon.classify(active, n)
    for n in sorted(n for n, r in decided.items() if r is None):
        out.append("NO RULE: " + n)
        problems += 1
    for r in active:
        for kind, p in automagicon.patterns(r):
            typed = overload_row(names, p) not in (None, p)
            hit = p in names if kind == "exact" else any(
                d is r and n.startswith(p) for n, d in decided.items())
            if p in automagicon.INSTRUCTIONS:  # an instruction, not an intrinsic of this LLVM
                continue
            if not hit and not typed:
                out.append("RULE WITHOUT INTRINSIC: %s (%s)" % (p, r["id"]))
                problems += 1
    return out, problems


def intrinsic_names(text):
    """Names in a listing of the pass, or in the comments of 'llvm-tblgen -gen-intrinsic-enums'."""
    cells = parse_cells(text)[1]
    return set(cells) or set(re.findall(r"// (llvm\.[a-z0-9][A-Za-z0-9._]*)(?: \(.*\))?$", text, re.M))


def nearest(matrices, major):
    return min(matrices, key=lambda m: (abs(m["llvm"] - major), m["llvm"]), default=None)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rules", default=os.path.join(ROOT, "rules"), help="directory of the rule files")
    sub = ap.add_subparsers(dest="cmd", required=True)
    for c in ("check", "update"):
        p = sub.add_parser(c)
        p.add_argument("--llvm", type=int, required=True)
        p.add_argument("--opt", required=True)
        p.add_argument("--plugin", required=True)
        p.add_argument("--evidence", required=c == "update")
        if c == "check":
            p.add_argument("--no-sde", action="store_true", help="the equivalence tests had no oracle: their results are not compared")
    sub.add_parser("verify")
    sub.add_parser("render")
    p = sub.add_parser("drift")
    p.add_argument("--llvm", type=int, required=True)
    p.add_argument("--names", required=True)
    a = ap.parse_args(argv)
    try:
        rules = automagicon.load(glob.glob(os.path.join(a.rules, "*.automagicon")))
        matrices = committed()
        if a.cmd == "drift":
            with open(a.names, encoding="utf-8") as f:
                names = intrinsic_names(f.read())
            if not names:
                raise RuleError("no intrinsic names in " + a.names)
            lines, problems = drift(rules, a.llvm, names, nearest(matrices, a.llvm))
            print("\n".join(lines + ["matrix: %d names without a rule or rules without a name" % problems]))
            return 1 if problems else 0
        if a.cmd == "render":
            write(MARKDOWN, render(rules, matrices))
            return 0
        if a.cmd == "verify":
            return report(verify(rules, matrices, read(MARKDOWN)), matrices)
        old = next((m for m in matrices if m["llvm"] == a.llvm), None)
        if a.cmd == "check" and old is None:
            listing = list_cells(a.opt, a.plugin, "x86-64", 64)[1]
            print("\n".join(drift(rules, a.llvm, set(listing), nearest(matrices, a.llvm))[0]))
            raise RuleError("no committed matrix for LLVM %d" % a.llvm)
        sde = a.cmd == "update" or (a.evidence and not a.no_sde)
        evidence = read_evidence(a.evidence, a.plugin, sde) if a.evidence else {}
        if a.evidence:
            wanted = {o for r in automagicon.for_llvm(rules, a.llvm) for o in r.get("oracle", []) if "/" in o}
            if wanted - set(evidence):
                raise RuleError("no evidence of %s: run the equivalence groups first" % ", ".join(sorted(wanted - set(evidence))))
            tests, rungs = plan(evidence)
        else:
            tests, rungs = old["tests"], {(r["cpu"], r["bits"]) for r in old["rungs"]}
        version = re.search(r"LLVM version (\S+)", subprocess.run([a.opt, "--version"], capture_output=True, text=True).stdout)
        new = build(rules, a.llvm, version.group(1), {r: list_cells(a.opt, a.plugin, *r) for r in rungs}, evidence, tests)
        if a.cmd == "update":
            os.makedirs(os.path.dirname(json_path(0)), exist_ok=True)
            write(json_path(a.llvm), dump(new))
            write(MARKDOWN, render(rules, committed()))
            return 0
        bad = list(differences(*((old, new) if sde else (without_results(old), without_results(new)))))
        bad += verify(rules, matrices, read(MARKDOWN))
        if not bad and old["llvm_version"] == new["llvm_version"] and sde and dump(new) != read(json_path(a.llvm)):
            bad.append("%s is not in the generated form" % os.path.basename(json_path(a.llvm)))
        return report(bad, matrices)
    except RuleError as e:
        sys.exit("matrix: %s" % e)


def report(bad, matrices):
    for b in bad[:40]:
        print("stale: " + b)
    if bad:
        print("matrix: %d differences; see \"Support matrix\" in docs/rules.md for the update" % len(bad))
        return 1
    print("matrix: LLVM %s ok" % ", ".join(str(m["llvm"]) for m in matrices))
    return 0


def read(path):
    if not os.path.exists(path):
        return ""
    with open(path, encoding="utf-8") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
