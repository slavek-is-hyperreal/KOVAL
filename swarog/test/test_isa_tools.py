#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The ISA scans (tools/check-isa.sh, tools/scan-asm.sh) must not call "clean" what they did not read.

Exit status of both: 0 clean, 1 findings, 2 not checked. Needs GNU as and objdump. The cases of
scan-asm that need a disassembly use a stand-in for XED; those with the real XED run when XED, SDE_DIR
or SDE is set and are reported as skipped otherwise.
"""
import os, subprocess, tempfile, unittest

TOOLS = os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "tools")
CHECK = os.path.join(TOOLS, "check-isa.sh")
SCAN = os.path.join(TOOLS, "scan-asm.sh")
# SDE_DIR, or the directory of SDE (the sde64 binary, as CMake passes it)
SDE = os.environ.get("SDE_DIR") or os.path.dirname(os.environ.get("SDE", ""))
XED = os.environ.get("XED") or (os.path.join(SDE, "xed64") if SDE else "")
if XED and not os.path.isfile(XED):
    XED = ""

# A stand-in for xed64: knows the chips IVYBRIDGE and HASWELL; "-i <file>" prints $FAKE_DIS.
FAKE_XED = r'''#!/bin/sh
case "$1" in
  -i) printf '%b' "${FAKE_DIS:-}"; exit "${FAKE_RC:-0}" ;;
esac
case "$3" in IVYBRIDGE|HASWELL) echo "ICLASS:     NOP"; exit 0 ;; esac
echo "Invalid chip name specified."; exit 1
'''
ONE_INSN = r"# SECTION 1 .text addr 0\nSYM f:\nXDIS 0: WIDENOP BASE I86 90 nop\n"


class Base(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        d = cls.d = cls.tmp.name
        for name, text in (("clean", ".text\nret\n"), ("avx2", ".text\nvpaddd %ymm0,%ymm1,%ymm2\nret\n"),
                           ("data", ".data\n.long 1\n")):
            subprocess.run(["as", "--64", "-o", os.path.join(d, name + ".o"), "-"], input=text, text=True, check=True)
        open(os.path.join(d, "empty"), "w").close()
        with open(os.path.join(d, "text.txt"), "w") as f:
            f.write("hello\n")
        with open(os.path.join(d, "avx2.o"), "rb") as f, open(os.path.join(d, "truncated.o"), "wb") as g:
            g.write(f.read(200))
        with open(os.path.join(d, "xed"), "w") as f:
            f.write(FAKE_XED)
        os.chmod(os.path.join(d, "xed"), 0o755)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def run_tool(self, *cmd, **env):
        return subprocess.run(cmd, cwd=self.d, capture_output=True, text=True,
                              env={**os.environ, "TMPDIR": self.d, **env})

    def assert_not_checked(self, r, name):
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
        self.assertIn(name, r.stderr)
        self.assertNotIn(" outside ", r.stdout)


class CheckIsa(Base):
    def test_clean(self):
        r = self.run_tool(CHECK, "clean.o", "ivb")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("instructions: 1, outside ivb: 0", r.stdout)

    def test_finding(self):
        r = self.run_tool(CHECK, "avx2.o", "ivb")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("outside ivb: 1", r.stdout)

    def test_not_checked(self):
        for name in ("no-such-file", "empty", "text.txt", "truncated.o", "data.o", "."):
            with self.subTest(name):
                self.assert_not_checked(self.run_tool(CHECK, name, "ivb"), name)

    def test_usage(self):
        for args, word in (((), "usage"), (("clean.o",), "usage"), (("clean.o", "nosuch"), "unknown level nosuch")):
            with self.subTest(args=args):
                self.assert_not_checked(self.run_tool(CHECK, *args), word)

    def test_unwritable_tmpdir(self):
        self.assert_not_checked(self.run_tool(CHECK, "clean.o", "ivb", TMPDIR="/no/such/dir"), "clean.o")


class ScanBin(Base):
    def scan(self, name, *args, **env):
        env.setdefault("XED", os.path.join(self.d, "xed"))
        return self.run_tool(SCAN, "bin", name, *(args or ("--cpu", "ivybridge")), **env)

    def test_clean(self):
        r = self.scan("clean.o", FAKE_DIS=ONE_INSN)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("1 instructions, 0 outside", r.stdout)

    def test_unreadable_input(self):
        for name in ("no-such-file", "empty", "text.txt", "."):
            with self.subTest(name):
                self.assert_not_checked(self.scan(name, FAKE_DIS=ONE_INSN), name)

    def test_no_instruction(self):
        self.assert_not_checked(self.scan("data.o"), "data.o")

    def test_xed_fails(self):
        self.assert_not_checked(self.scan("clean.o", FAKE_DIS=ONE_INSN, FAKE_RC="3"), "clean.o")
        self.assert_not_checked(self.scan("clean.o", XED="/bin/false"), "/bin/false")
        self.assert_not_checked(self.scan("clean.o", XED="/no/such/xed"), "/no/such/xed")

    def test_unknown_chip(self):
        self.assert_not_checked(self.scan("clean.o", "--chip", "NOSUCH", FAKE_DIS=ONE_INSN), "NOSUCH")

    @unittest.skipUnless(XED, "no XED (XED, SDE_DIR, SDE)")
    def test_real_xed(self):
        r = self.scan("avx2.o", XED=XED)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        r = self.scan("clean.o", XED=XED)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        for name in ("truncated.o", "data.o"):
            with self.subTest(name):
                self.assert_not_checked(self.scan(name, XED=XED), name)
        self.assert_not_checked(self.scan("avx2.o", "--chip", "NOSUCH", XED=XED), "NOSUCH")

    @unittest.skipUnless(XED, "no XED (XED, SDE_DIR, SDE)")
    def test_every_cpu_has_a_chip(self):
        import importlib.util
        spec = importlib.util.spec_from_file_location("scan_asm", os.path.join(TOOLS, "scan-asm.py"))
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        for chip in sorted(set(m.CPU2CHIP.values())):
            with self.subTest(chip):
                r = self.scan("clean.o", "--chip", chip, XED=XED)
                self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


class ScanSrc(Base):
    def test_clean(self):
        with open(os.path.join(self.d, "clean.c"), "w") as f:
            f.write("int f(void) { return 0; }\n")
        r = self.run_tool(SCAN, "src", "clean.c")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_not_checked(self):
        os.makedirs(os.path.join(self.d, "nosource"), exist_ok=True)
        if not os.path.islink(os.path.join(self.d, "dangling.c")):
            os.symlink("no-such-target", os.path.join(self.d, "dangling.c"))
        for name in ("no-such-dir", "no-such.c", "nosource", "text.txt", "dangling.c"):
            with self.subTest(name):
                r = self.run_tool(SCAN, "src", name)
                self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
                self.assertIn(name, r.stderr)


if __name__ == "__main__":
    unittest.main()
