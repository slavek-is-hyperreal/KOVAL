#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""What swarog-as replaces, refuses and reports (group asm). Needs SWAROG_AS_BIN."""
import json, os, resource, subprocess, sys, tempfile, unittest

BIN = os.path.abspath(os.environ["SWAROG_AS_BIN"])
CC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "asm", "swarog-cc")
GONE = ("shlx", "andn", "mulx", "pdep", "tzcnt", "lzcnt", "popcnt", "movbe", "rorx", "bzhi")


def read(path, mode="r"):
    with open(path, mode) as f:
        return f.read()


class Asm(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name
        self.args = os.path.join(self.d, "args")
        self.fake = self.file("fake", "#!/bin/sh\nprintf '%%s\\n' \"$@\" > %s\ncat > %s/stdin\nexit 7\n" % (self.args, self.d))
        os.chmod(self.fake, 0o755)

    def tearDown(self):
        self.tmp.cleanup()

    def file(self, name, text):
        p = os.path.join(self.d, name)
        with open(p, "w") as f:
            f.write(text)
        return p

    def run_as(self, text, *options, env=None, stdin=False, limit=None, cpu="ivybridge"):
        """(exit status, report or None, the object's code)"""
        rep = tempfile.mkdtemp(dir=self.d)
        out = os.path.join(self.d, "out.o")
        if os.path.exists(out):
            os.remove(out)
        e = {"PATH": os.environ["PATH"], "SWAROG_TARGET_CPU": cpu, "SWAROG_REPORT": rep, "SWAROG_AS": self.fake}
        e.update(env or {})
        cap = (lambda: resource.setrlimit(resource.RLIMIT_AS, (limit, limit))) if limit else None
        src = "-" if stdin else self.file("in.s", text)
        r = subprocess.run([BIN, *options, "-o", out, src], env=e, input=text.encode() if stdin else b"", cwd=self.d,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, preexec_fn=cap, timeout=200)
        reports = [json.loads(read(os.path.join(rep, n))) for n in os.listdir(rep)]
        self.assertLessEqual(len(reports), 1)
        code = ""
        if r.returncode == 0:
            m = ["-M", "i386"] if "--32" in options else []
            code = subprocess.run(["objdump", "-dr", "--no-show-raw-insn", *m, out], check=True, stdout=subprocess.PIPE).stdout.decode()
        return r.returncode, (reports[0] if reports else None), code

    def replaced(self, text, *options, n=1, **k):
        rc, rep, code = self.run_as(text, *options, **k)
        self.assertEqual(rc, 0, rep)
        self.assertEqual(rep["assembly"]["status"], "rewritten")
        self.assertEqual(sum(s["action"] == "replaced" for s in rep["assembly"]["sites"]), n)
        for s in rep["assembly"]["sites"]:
            if s["action"] == "replaced":
                self.assertEqual((s["rule"], s["test"]), ("asm." + s["instruction"], "asm/gpr"))
        return rep, code

    def refused(self, text, reason, *options, **k):
        """The ordinary assembler gets the file, and the report says why."""
        rc, rep, _ = self.run_as(text, *options, **k)
        self.assertEqual(rc, 7, "the file was rewritten: " + text)
        a = rep["assembly"]
        reasons = [s.get("reason", "") for s in a["sites"]] + [a.get("reason", "")]
        self.assertTrue(any(reason in r for r in reasons), reasons)
        self.assertTrue(all(s["action"] == "refused" for s in a["sites"]))
        return rep

    # ---- what is replaced ----
    def test_forms(self):
        for text in ("shlx %rax, %rbx, %rcx", "shlxl %eax, (%rsp), %ecx", ".intel_syntax noprefix\nandn eax, ebx, [rsp+4]",
                     "mulx %gs:8(%rsi), %rax, %rdx", "tzcntw %ax, %bx", "movbe %r15, sym(%rip)", "adoxq %rsp, %rbx",
                     "pdep sym@GOTPCREL(%rip), %rax, %rax", "bzhi %eax, 4(%eax,%ebx,2), %r15d"):
            _, code = self.replaced(text + "\n")
            self.assertFalse([l for l in code.splitlines() if any(g in l for g in GONE)], code)
        self.replaced("shlx %eax, %ebx, %ecx\n", "--32")

    def test_macros_and_lines(self):
        text = "\n.macro two a\n shlx \\a, \\a, \\a\n .rept 3\n andn \\a, \\a, \\a\n .endr\n.endm\n two %rax\n\n nop\n two %rbx\n"
        rep, _ = self.replaced(text, n=8)
        self.assertEqual([s["line"] for s in rep["assembly"]["sites"]], [8] * 4 + [11] * 4)

    def test_preprocessed_lines(self):
        rep, _ = self.replaced('# 1 "a/b.S"\n# 40 "a/c.h" 1\nshlx %rax, %rbx, %rcx\n# 9 "a/b.S" 2\nandn %rax, %rbx, %rcx\n', n=2)
        self.assertEqual([(s["file"], s["line"]) for s in rep["assembly"]["sites"]], [("a/c.h", 40), ("a/b.S", 9)])

    def test_options(self):
        self.file("inc.h", ".macro m\nshlx %rax, %rbx, %rcx\n.endm\n")
        os.mkdir(os.path.join(self.d, "i"))
        self.file("i/other.h", ".if X\nm\n.endif\n")
        self.replaced('.include "inc.h"\n.include "other.h"\n', "--64", "-I", "i", "--defsym", "X=1", "--noexecstack", "-g")
        self.replaced("shlx %rax, %rbx, %rcx\n", stdin=True)

    def test_same_offsets_elsewhere(self):
        # Labels, jumps and data of the file still agree after the code grew.
        _, code = self.replaced("a: jmp b\n shlx %rax, %rbx, %rcx\n b: ret\n .size a, .-a\n .section .rodata\n .long b-a\n .quad b\n")
        self.assertRegex(code, r"jmp .*<b>")

    # ---- what stays: single instructions ----
    def test_sites_refused(self):
        for text, why in (("shlx %rax, %rbx, %rsp", "writes the stack pointer"),
                          (".byte 0x67\nshlx %rax, %rbx, %rcx", "may be a prefix"),
                          (".cfi_startproc\n.cfi_escape 0x0f,3,0x77,0,6\nshlx %rax, %rbx, %rcx\n.cfi_endproc", ".cfi_escape"),
                          (".code32\nshlx %eax, %ebx, %ecx", "another processor mode"),
                          ('.section .w,"awx",@progbits\nshlx %rax, %rbx, %rcx', "writable"),
                          (".data\nshlx %rax, %rbx, %rcx", "not in a section of code"),
                          ("shlx %rax, 0x7ffffff0(%rsp), %rcx", "displacement"),
                          (".byte 0xc4,0xe2,0xf9,0xf7,0xcb\nnop", "raw bytes"),
                          ("vpaddd %ymm0, %ymm1, %ymm2", "needs avx2"), ("vfmadd213ps %xmm0, %xmm1, %xmm2", "needs fma"),
                          ("vpaddd %zmm0, %zmm1, %zmm2", "needs avx512f"), ("kmovw %eax, %k1", "needs avx512f"),
                          ("vpaddd %xmm0, %xmm1, %xmm17", "needs avx512f"), ("sha256rnds2 %xmm1, %xmm2", "needs sha"),
                          ("vpbroadcastd (%rax), %xmm1", "needs avx2"), ("vbroadcastss %xmm0, %xmm1", "needs avx2")):
            rep = self.refused(text + "\n", why)
            self.assertEqual(rep["assembly"]["sites_total"], 1, text)
        self.refused("crc32q %rax, %rbx\n", "needs sse4.2", cpu="core2")
        self.refused("pshufb %xmm0, %xmm1\n", "needs ssse3", cpu="x86-64")

    def test_native_is_silent(self):
        for text, cpu in (("shlx %rax, %rbx, %rcx\nvpaddd %ymm0, %ymm1, %ymm2", "haswell"),
                          ("vaddps %ymm0, %ymm1, %ymm2\nvpaddd %xmm0, %xmm1, %xmm2\nvbroadcastss (%rax), %ymm1\n"
                           "popcnt %eax, %eax\nmovq %rax, %xmm0\nmovsd (%rax), %xmm0\nmovsl\ncrc32q %rax, %rbx", "ivybridge")):
            rc, rep, _ = self.run_as(text + "\n", cpu=cpu)
            self.assertEqual((rc, rep), (7, None))

    # ---- what makes the whole file stay ----
    def test_files_refused(self):
        site = "shlx %rax, %rbx, %rcx\n"
        for text, why in (("a: " + site + "jmp a+3\n", "points into code"),
                          (site + "jmp .+5\nnop\n", "points into code"),
                          (".byte 0xeb,0x07\n" + site + "nop\n", "raw bytes: its distance"),
                          ("nop\n.byte 0x75\n.byte 0x07\n" + site, "raw bytes: its distance"),
                          ("jmp a\na: .byte 0x0f,0x84,7,0,0,0\nb: " + site, "raw bytes: its distance"),
                          (site + "lea a(%rip), %rdx\nadd %rax, %rdx\njmp *%rdx\na: nop\n", "computed address"),
                          (site + "call 1f\n1: pop %rdx\nadd $9, %rdx\njmp *%rdx\n", "computed address"),
                          (site + "lea 0(%rip), %rax\n mov 5(%rip), %rax\n", "instruction pointer"),
                          (site + "jmp 0x1234\n", "written as a number"),
                          (site + "nop\n.byte 0x06,0x06\nnop\n", "cannot be read")):
            self.refused(text, why)

    def test_tables_do_not_matter(self):
        # The same bytes in a table nobody runs, a jump whose distance the assembler computes, and
        # a jump that stays inside its bytes.
        site = "shlx %rax, %rbx, %rcx\n"
        self.replaced(site + "ret\nt: .byte 0xeb,0x07,0x06\n.p2align 4\nf: ret\n")
        self.replaced("jmp f\nt: .byte 0xeb,0x07\nf: " + site)
        self.replaced(".byte 0xe9\n.long f-1f\n1: " + site + "f: ret\n")
        self.replaced(".byte 0xeb,0x01,0x90\n" + site)
        self.replaced(site + "lea t(%rip), %rdx\nmov (%rdx,%rax,8), %rdx\nret\n.section .rodata\nt: .quad 1\n")

    def test_code_that_measures_itself(self):
        site = "shlx %rax, %rbx, %rcx\n"
        self.refused("a: " + site + ".if . - a > 8\n" + site + ".endif\n", "does not fit the file")
        self.refused("jrcxz b\n" + site * 9 + "b: ret\n", "does not fit the file")
        self.refused("a: " + site + ".org a + 16\nret\n", "does not fit the file")

    # ---- hostile or unknown input: the ordinary assembler decides, nothing breaks ----
    def test_hostile(self):
        big = 600 << 20
        for text in ('.incbin "/dev/zero"\n', ".macro m\nm\nm\n.endm\nm\n", ".rept 100000000\nshlx %rax,%rbx,%rcx\n.endr\n",
                     "no such thing\n", '.incbin "/no/such/file"\n', "\x00\x01\xff", ".zero 0x7fffffffffffffff\n"):
            rc, rep, _ = self.run_as(text, limit=big)
            self.assertEqual(rc, 7, text)
            self.assertEqual(rep["assembly"]["status"], "not_read", text)
            self.assertTrue(rep["assembly"]["reason"])

    def test_original_arguments(self):
        rc, rep, _ = self.run_as("shlx %rax, %rbx, %rcx\n", "--64", "--listing-lhs-width=5")
        self.assertEqual(rc, 7)
        self.assertIn("--listing-lhs-width=5", rep["assembly"]["reason"])
        self.assertEqual(read(self.args).split("\n")[:3], ["--64", "--listing-lhs-width=5", "-o"])
        text = "vpaddd %ymm0, %ymm1, %ymm2\n" * 5000
        rc, _, _ = self.run_as(text, stdin=True)
        self.assertEqual((rc, read(os.path.join(self.d, "stdin"))), (7, text))

    def test_report_that_cannot_be_written(self):
        rc, _, _ = self.run_as("shlx %rax, %rbx, %rcx\n", env={"SWAROG_REPORT": "/no/such/directory"})
        self.assertEqual(rc, 1)

    # ---- the compiler wrapper ----
    def test_compiler_wrapper(self):
        clang = os.environ.get("CLANG", "clang-18")
        clang = subprocess.run(["sh", "-c", 'command -v "$1"', "sh", clang], check=True, stdout=subprocess.PIPE).stdout.decode().strip()
        os.makedirs(os.path.join(self.d, "sw/bin"))
        os.makedirs(os.path.join(self.d, "sw/as"))
        cc = os.path.join(self.d, "sw/bin/swarog-cc")
        os.symlink(BIN, os.path.join(self.d, "sw/as/as"))
        with open(CC) as f:
            self.file("sw/bin/swarog-cc", f.read())
        os.chmod(cc, 0o755)
        rep = os.path.join(self.d, "rep")
        os.mkdir(rep)
        env = {"PATH": os.environ["PATH"], "SWAROG_TARGET_CPU": "ivybridge", "SWAROG_REPORT": rep, "TMPDIR": self.d}
        self.file("a b.S", "#ifdef W\n .globl f\nf: shlx %rax, W(%rbx), %rcx\n ret\n#endif\n")
        self.file("none.s", " .globl g\ng: ret\n")
        self.file("m.c", "int main(void) { return 0; }\n")

        def cc_run(*a):
            return subprocess.run([cc, clang, *a], cwd=self.d, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

        def code(p):
            return subprocess.run(["objdump", "-d", "--no-show-raw-insn", os.path.join(self.d, p)], stdout=subprocess.PIPE).stdout.decode()
        r = cc_run("-DW=8", "-MD", "-c", "a b.S", "-o", "a.o")
        self.assertEqual((r.returncode, r.stderr), (0, b""))
        self.assertIn("pushf", code("a.o"))
        self.assertNotIn("shlx", code("a.o"))
        self.assertEqual(json.loads(read(os.path.join(rep, os.listdir(rep)[0])))["assembly"]["sites"][0]["file"], "a b.S")
        r = cc_run("-DW=8", "m.c", "a b.S", "none.s", "-o", "prog")   # several files and a link in one call
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("shlx", code("prog"))
        self.assertEqual(cc_run("-c", "none.s", "-o", "n1.o").returncode, 0)
        subprocess.run([clang, "-c", "none.s", "-o", "n2.o"], cwd=self.d, check=True)
        self.assertEqual(read(self.d + "/n1.o", "rb"), read(self.d + "/n2.o", "rb"))
        r = cc_run("-c", "missing.S", "-o", "x.o")
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(r.stderr.count(b"missing.S"), 1)
        self.assertFalse([n for n in os.listdir(self.d) if n.startswith("swarog-cc.")])


if __name__ == "__main__":
    unittest.main()
