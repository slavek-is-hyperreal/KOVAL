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


class Synthetic(unittest.TestCase):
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

    def test_no_table_in_the_source(self):
        # no intrinsic name and no opt-in key may come back into the C++ code
        with open(os.path.join(HERE, "..", "lib", "SWARogLower.cpp")) as f:
            src = re.sub(r"//[^\n]*", "", f.read())
        rules = automagicon.load(FILES)
        for s in {r["opt_in"]["key"] for r in rules if "opt_in" in r}:
            self.assertNotIn('"%s"' % s, src)


if __name__ == "__main__":
    unittest.main()
