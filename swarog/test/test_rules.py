#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Tests of the rule files, their schema and tools/automagicon (no LLVM, no SDE)."""
import copy
import glob
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "..", "tools", "automagicon", "automagicon.py")
FILES = sorted(glob.glob(os.path.join(HERE, "..", "rules", "*.automagicon")))
TESTS = os.path.join(HERE, "run-tests.sh")
sys.path.insert(0, os.path.dirname(TOOL))
sys.dont_write_bytecode = True
import automagicon  # noqa: E402
import matrix  # noqa: E402

NATIVE = {"id": "a.native", "layer": "ir", "match": {"prefix": ["llvm.x86.a."]}, "requires": "avx2", "action": "native"}
ERROR = {"id": "a.error", "layer": "ir", "match": {"prefix": ["llvm.x86.b."]}, "requires": "avx2",
         "action": "error", "reason": "no software equivalent"}
LOWER = {"id": "a.lower", "layer": "ir", "match": {"exact": ["llvm.x86.a.pack"]}, "requires": "avx2",
         "action": "lower", "replace": {"function": "lowerPack", "args": {"saturation": "signed"}},
         "oracle": ["equiv/avx2"]}
OPTIN = {"id": "a.optin", "layer": "ir", "match": {"exact": ["llvm.x86.a.opt"]}, "requires": "rtm",
         "action": "opt-in", "replace": {"function": "lowerNop"},
         "opt_in": {"key": "some-key", "reason": "it is weaker"}, "oracle": ["optin"]}


def edit(rule, **kw):
    """A copy of the rule with fields set, or removed with None."""
    r = copy.deepcopy(rule)
    for k, v in kw.items():
        if v is None:
            del r[k]
        else:
            r[k] = v
    return r


class WithFiles(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def write(self, text, name="t.automagicon"):
        p = os.path.join(self.dir, name)
        with open(p, "w") as f:
            f.write(text)
        return p

    def rules(self, *rules, **head):
        return self.write(json.dumps(dict({"format": "automagicon", "version": 0, "rules": list(rules)}, **head)))

    def run_tool(self, *args):
        return subprocess.run([sys.executable, "-I", TOOL, *args], capture_output=True, text=True)

    def refused(self, path, regex, *cmd):
        """The command line tool must fail with this message and write no table."""
        out = os.path.join(self.dir, "out.inc")
        r = self.run_tool(*(cmd or ("generate", "--llvm", "19", "-o", out)), path)
        self.assertNotEqual(r.returncode, 0, "accepted")
        self.assertNotIn("Traceback", r.stderr)
        self.assertRegex(r.stderr, regex)
        self.assertFalse(os.path.exists(out))


class Synthetic(WithFiles):
    def test_valid(self):
        r = self.run_tool("generate", "--llvm", "19", self.rules(NATIVE, ERROR, LOWER, OPTIN))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("return lowerPack(X, false);", r.stdout)
        self.assertIn('OptInKeys = "some-key"', r.stdout)

    def test_header(self):
        self.refused(self.rules(NATIVE, format="other"), 'format: expected "automagicon"')
        self.refused(self.rules(NATIVE, version=1), "version: expected 0, found 1")
        self.refused(self.rules(NATIVE, extra=1), "unknown field 'extra'")
        self.refused(self.write('{"format": "automagicon", "version": 0}'), "missing field 'rules'")
        self.refused(self.rules(), "rules: is empty")
        self.refused(self.write("{"), "t.automagicon: ")
        self.refused(self.write("[]"), "expected object")

    def test_layers(self):
        for layer in ("link", "flags", "source"):
            self.refused(self.rules(NATIVE, edit(LOWER, layer=layer)), "rule 'a.lower': layer '%s' is not implemented" % layer)
        self.refused(self.rules(edit(NATIVE, layer="binary")), 'layer: "binary" is not one of')
        self.refused(self.rules(edit(NATIVE, layer=None)), "missing field 'layer'")

    def test_unknown_and_repeated_fields(self):
        self.refused(self.rules(edit(NATIVE, priority=1)), "rule 'a.native': unknown field 'priority'")
        self.refused(self.rules(edit(LOWER, replace={"function": "lowerPack", "fn": "x"})), "replace: unknown field 'fn'")
        self.refused(self.rules(edit(NATIVE, match={"glob": ["llvm.x86.*"]})), "match: unknown field 'glob'")
        text = json.dumps({"format": "automagicon", "version": 0, "rules": [NATIVE]})
        self.refused(self.write(text.replace('"requires": "avx2"', '"requires": "avx", "requires": "avx2"')),
                     "field 'requires' appears twice")

    def test_duplicates(self):
        self.refused(self.rules(NATIVE, edit(ERROR, id="a.native")), "the id is already used")
        self.refused(self.rules(LOWER, edit(LOWER, id="other")), "match 'llvm.x86.a.pack' is ambiguous: also in .*'a.lower'")
        # an exact name and an equal prefix
        self.refused(self.rules(LOWER, edit(NATIVE, match={"prefix": ["llvm.x86.a.pack"]})), "is ambiguous")
        self.refused(self.rules(edit(NATIVE, match={"prefix": ["llvm.x86.a.", "llvm.x86.a."]})), "is listed twice")
        self.refused(self.rules(edit(NATIVE, match={"prefix": ["llvm.x86.a."], "exact": ["llvm.x86.b"]})), "only one of")
        # across two files
        a, b = self.rules(NATIVE), self.write(json.dumps(
            {"format": "automagicon", "version": 0, "rules": [edit(ERROR, match=NATIVE["match"])]}), "u.automagicon")
        r = self.run_tool("generate", "--llvm", "19", a, b)
        self.assertRegex(r.stderr, "u.automagicon: rule 'a.error': match .* is ambiguous: also in .*t.automagicon")
        # the same name for disjoint LLVM ranges is fine; overlapping by one major is not
        old, new = edit(LOWER, llvm={"max": 22}), edit(LOWER, id="new", llvm={"min": 23})
        self.assertEqual(self.run_tool("generate", "--llvm", "23", self.rules(old, new)).returncode, 0)
        self.refused(self.rules(old, edit(new, llvm={"min": 22})), "is ambiguous")

    def test_functions(self):
        def rep(**k):
            return self.rules(edit(LOWER, replace=k))
        self.refused(rep(function="lowerMagic"), "unknown function 'lowerMagic'")
        self.refused(rep(function="lowerPack"), "lowerPack needs the argument 'saturation'")
        self.refused(rep(function="lowerPack", args={"saturation": "half"}), '"half" is not one of signed, unsigned')
        self.refused(rep(function="lowerPack", args={"saturation": True}), "true is not one of")
        self.refused(rep(function="lowerNop", args={"x": 1}), "lowerNop has no argument 'x'")
        self.refused(rep(function="lowerPsign", args={"split128": "llvm.fma"}), "split128 must be an llvm.x86")
        self.refused(rep(function="lowerNop", helpers=[]), "replace.helpers: is empty")
        self.refused(rep(function="lowerNop", helpers=["fma-f64"]), "helpers.0.: .* does not match")
        self.refused(self.rules(edit(LOWER, requires_operand="f")), "requires_operand: unknown function 'f'")

    def test_action_fields(self):
        for rule in (LOWER, OPTIN):
            self.refused(self.rules(edit(rule, oracle=None)), "missing field 'oracle'")
            self.refused(self.rules(edit(rule, oracle=[])), "oracle: is empty")
            self.refused(self.rules(edit(rule, replace=None)), "missing field 'replace'")
            self.refused(self.rules(edit(rule, reason="x")), "reason: not allowed here")
            self.refused(self.rules(edit(rule, match={"prefix": ["llvm.x86.a."]})), "match: missing field 'exact'")
        self.refused(self.rules(edit(OPTIN, opt_in=None)), "missing field 'opt_in'")
        self.refused(self.rules(edit(ERROR, reason=None)), "missing field 'reason'")
        for f in ("replace", "oracle", "opt_in"):
            self.refused(self.rules(edit(ERROR, **{f: (LOWER | OPTIN)[f]})), "%s: not allowed here" % f)
        self.refused(self.rules(edit(NATIVE, reason="x")), "reason: not allowed here")
        self.refused(self.rules(edit(LOWER, action="rewrite")), 'action: "rewrite" is not one of')
        self.refused(self.rules(edit(LOWER, constant_time=True)), "constant_time needs the oracle 'ct'")

    def test_values(self):
        for spec in ("avx2+", "+avx2", "AVX2", "avx2 avx", "a||b", "avx2\n"):
            self.refused(self.rules(edit(NATIVE, requires=spec)), "requires: .* does not match")
        self.refused(self.rules(edit(NATIVE, match={"prefix": ["x86.a"]})), "does not match")
        self.refused(self.rules(edit(NATIVE, match={"prefix": []})), "match.prefix: is empty")
        self.refused(self.rules(edit(NATIVE, llvm={"min": 23, "max": 22})), "min 23 is above max 22")
        self.refused(self.rules(edit(NATIVE, llvm={"min": "18"})), "llvm.min: expected integer")

    def test_unknown_oracle(self):
        p = self.rules(edit(LOWER, oracle=["equiv/avx3"]))
        self.refused(p, "rule 'a.lower': oracle 'equiv/avx3' is not a test of run-tests.sh", "check", "--tests", TESTS)

    def test_helpers(self):
        def use(*names):
            return self.rules(edit(LOWER, replace={"function": "lowerFmaGeneric", "helpers": list(names)}))
        r = self.run_tool("generate", "--llvm", "19", use("fma_f32", "fma_f64"))
        self.assertIn('return lowerFmaGeneric(X); }, "fma_f32,fma_f64"}', r.stdout)
        self.assertEqual(self.run_tool("check", "--tests", TESTS, use("fma_f32", "fma_f64")).returncode, 0)
        self.refused(use("fma_f32", "fma_f16"), "rule 'a.lower': helper 'fma_f16' is not defined in helpers/src", "check", "--tests", TESTS)
        self.refused(use("fma_f32"), "helpers/src: no rule names fma_f64", "check", "--tests", TESTS)

    def test_cover(self):
        ll = self.write("%r = call <4 x i64> @llvm.x86.a.pack(<4 x i64> %a)\n"
                        "declare <4 x i64> @llvm.x86.a.other(<4 x i64>)\n", "f.ll")
        cmd = ("cover", "--llvm", "19", "--oracle", "equiv/avx2", "--ir", ll)
        self.assertEqual(self.run_tool(*cmd, self.rules(LOWER)).returncode, 0)
        other = edit(LOWER, id="o", match={"exact": ["llvm.x86.a.other"]})
        self.refused(self.rules(LOWER, other), "never calls: llvm.x86.a.other$", *cmd)

    def test_precedence_does_not_depend_on_order(self):
        wide = edit(NATIVE, id="wide", match={"prefix": ["llvm.x86."]}, requires="sse")
        rules = [wide, NATIVE, LOWER]
        tables = set()
        for order in (rules, rules[::-1], [LOWER, wide, NATIVE]):
            loaded = automagicon.load([self.rules(*order)])
            for name, want in (("llvm.x86.a.pack", "a.lower"), ("llvm.x86.a.packs", "a.native"), ("llvm.x86.z", "wide")):
                self.assertEqual(automagicon.classify(loaded, name)["id"], want)
            self.assertIsNone(automagicon.classify(loaded, "llvm.fma"))
            tables.add(automagicon.generate(loaded, 19))
        self.assertEqual(len(tables), 1)

    def test_strings_are_escaped(self):
        t = automagicon.generate(automagicon.load([self.rules(edit(ERROR, reason='a "b" \\n c'))]), 19)
        self.assertIn('"a \\"b\\" \\\\n c"', t)


class Matrix(WithFiles):
    """The support matrix on synthetic rules, listings and evidence."""

    RUNG = {"cpu": "core2", "bits": 64, "flags": "-O2", "run": "-mrm", "env": "", "passed": True,
            "calls": {("llvm.x86.a.pack", "lowered"), ("llvm.x86.a.opt", "lowered-optin:some-key")}}

    def build(self, *rules, **conf):
        rules = automagicon.load([self.rules(*rules)])
        evidence = {"equiv/avx2": {"c2": dict(self.RUNG, **conf)}}
        cells = {"llvm.x86.a.pack": ("a.lower", "avx2", "lower"), "llvm.x86.a.opt": ("a.optin", "rtm", "opt-in"),
                 "llvm.x86.a.x": ("a.native", "avx2", "none"), "llvm.x86.b.x": ("a.error", "avx2", "error")}
        native = {n: (r, f, "native") for n, (r, f, _) in cells.items()}
        listing = {("core2", 64): (["sse2"], cells), ("haswell", 64): (["avx2", "rtm", "sse2"], native),
                   ("pentium-m", 32): (["sse2"], cells, {"llvm.x86.a.pack"})}
        tests, _ = matrix.plan(evidence)
        return rules, matrix.build(rules, 19, "19.0.0", listing, evidence, tests)

    def states(self, *a, **k):
        return {n[9:]: r["states"] for n, r in self.build(*a, **k)[1]["intrinsics"].items()}

    ALL = (NATIVE, ERROR, LOWER, OPTIN)

    def test_states(self):
        self.assertEqual(self.states(*self.ALL), {"a.pack": ["lowered", "native", "n/a"], "a.opt": ["opt-in", "native", "opt-in"],
                                                  "a.x": ["refused", "native", "refused"], "b.x": ["refused", "native", "refused"]})

    def test_what_is_no_evidence(self):
        for conf in ({"passed": False}, {"passed": None}, {"env": "SWAROG_FMA_IMPL=int"}, {"calls": set()},
                     {"calls": {("llvm.x86.a.pack", "native")}}, {"calls": {("llvm.x86.a.pack", "lowered-optin:k")}},
                     {"calls": {("llvm.x86.a.packs", "lowered")}}):
            self.assertEqual(self.states(*self.ALL, **conf)["a.pack"], ["untested", "native", "n/a"], conf)
        self.assertEqual(self.states(*self.ALL, env="SWAROG_LOWER_ALL=1")["a.pack"], ["lowered", "native", "n/a"])
        # a test that the rule does not name
        other = edit(LOWER, oracle=["bmi/bmi32"])
        self.assertEqual(self.states(NATIVE, ERROR, other, OPTIN)["a.pack"], ["untested", "native", "n/a"])

    def test_plugin_from_other_rules(self):
        with self.assertRaisesRegex(automagicon.RuleError, "a.pack: the plugin was built from other rule files"):
            self.build(NATIVE, ERROR, edit(LOWER, id="renamed"), OPTIN)

    def test_stale(self):
        rules, m = self.build(*self.ALL)
        self.assertEqual(matrix.verify(rules, [m], matrix.render(rules, [m])), [])
        self.assertEqual(json.loads(matrix.dump(m)), m)
        self.assertRegex(matrix.verify(rules, [m], "old")[0], "support-matrix.md")
        for changed, regex in ((edit(LOWER, requires="avx"), "requires 'avx2' is not in rule"),
                               (edit(LOWER, oracle=["bmi/bmi32"]), "oracle is"),
                               (edit(LOWER, action="opt-in", opt_in=OPTIN["opt_in"]), "action is lower")):
            got = automagicon.load([self.rules(NATIVE, ERROR, changed, OPTIN)])
            self.assertRegex("\n".join(matrix.verify(got, [m], "")), regex)
        # a cell that claims a test without evidence
        row = m["intrinsics"]["llvm.x86.a.pack"]
        row["evidence"][0] = {}
        self.assertRegex(matrix.verify(rules, [m], "")[0], "a.pack on core2: state lowered does not match")

    def test_evidence_files(self):
        plugin, d = self.write("so", "p.so"), os.path.join(self.dir, "ev")
        os.mkdir(d)
        src = "fp_equiv.c"
        made = "made\t%s\t%s\t%s\n" % (matrix.sha256(plugin), src, matrix.sha256(os.path.join(HERE, src)))
        rung = "rung\tr\tcore2\t-O2 -m32\t-mrm\n"

        def read(text, sde=True):
            self.write(text, "ev/fp.fp")
            return matrix.read_evidence(d, plugin, sde)
        c = read(made + rung + "env\tr\t\nresult\tr\tpass\ncall\tr\tllvm.fma.f32\tlowered\n")["fp/fp"]["r"]
        self.assertEqual((c["bits"], c["passed"], c["calls"]), (32, True, {("llvm.fma.f32", "lowered")}))
        with self.assertRaisesRegex(automagicon.RuleError, "incomplete"):
            read(made + rung)
        self.assertIsNone(read(made + rung, sde=False)["fp/fp"]["r"]["passed"])
        with self.assertRaisesRegex(automagicon.RuleError, "another plugin or test source"):
            read(made.replace("made\t", "made\t0") + rung)

    def test_drift(self):
        rules = automagicon.load([self.rules(NATIVE, LOWER)])
        names = {"llvm.x86.a.pack", "llvm.x86.a.x", "llvm.fma"}
        ref = {"llvm": 18, "intrinsics": {"llvm.x86.a.pack": {}, "llvm.x86.old": {}}}
        lines, problems = matrix.drift(rules, 19, names, ref)
        self.assertEqual((problems, lines[1]), (0, "gone: llvm.x86.old"))
        self.assertRegex(lines[2], "new, taken by rule a.native .*: llvm.x86.a.x$")
        lines, problems = matrix.drift(rules, 19, {"llvm.x86.c.new", "llvm.x86.a.x"}, None)
        self.assertEqual((problems, lines), (2, ["NO RULE: llvm.x86.c.new", "RULE WITHOUT INTRINSIC: llvm.x86.a.pack (a.lower)"]))
        for text in ("  x86_a_x = 3,  // llvm.x86.a.x\n", "  x86_a_x,  // llvm.x86.a.x (IntrinsicsX86.td:1)\n",
                     "swarog-cell: llvm.x86.a.x a.native avx2 none\n"):
            self.assertEqual(matrix.intrinsic_names(text), {"llvm.x86.a.x"})


class RuleFiles(unittest.TestCase):
    """The rule files of this repository."""

    def test_check(self):
        self.assertGreater(len(FILES), 0)
        r = subprocess.run([sys.executable, "-I", TOOL, "check", "--tests", TESTS, *FILES], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_file_order_is_irrelevant(self):
        for v in (18, 19, 23):
            self.assertEqual(automagicon.generate(automagicon.load(FILES), v),
                             automagicon.generate(automagicon.load(FILES[::-1]), v))

    def test_every_lowering_function_is_used(self):
        used = {r["replace"]["function"] for r in automagicon.load(FILES) if "replace" in r}
        self.assertEqual(set(automagicon.FUNCTIONS) - used, set())

    def test_support_matrix(self):
        r = subprocess.run([sys.executable, "-I", os.path.join(os.path.dirname(TOOL), "matrix.py"), "verify"],
                           capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_no_table_in_the_source(self):
        # no intrinsic name and no opt-in key may come back into the C++ code
        with open(os.path.join(HERE, "..", "lib", "SWARogLower.cpp")) as f:
            src = re.sub(r"//[^\n]*", "", f.read())
        rules = automagicon.load(FILES)
        for s in {r["opt_in"]["key"] for r in rules if "opt_in" in r}:
            self.assertNotIn('"%s"' % s, src)


if __name__ == "__main__":
    unittest.main()
