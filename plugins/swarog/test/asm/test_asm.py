#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""What swarog-as replaces, refuses and reports (group asm). Needs SWAROG_AS_BIN."""
import json, os, re, resource, subprocess, sys, tempfile, unittest

BIN = os.path.abspath(os.environ["SWAROG_AS_BIN"])
CC = os.environ.get("SWAROG_CC_FILE") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "asm", "swarog-cc")
GONE = ("shlx", "andn", "mulx", "pdep", "tzcnt", "lzcnt", "popcnt", "movbe", "rorx", "bzhi")


def read(path, mode="r"):
    with open(path, mode) as f:
        return f.read()


def no_core():
    """No core dump. 0 does not stop a piped handler, 1 does; where the hard limit is 0 already it
    cannot be raised, and that is fine."""
    hard = resource.getrlimit(resource.RLIMIT_CORE)[1]
    if hard != 0:
        resource.setrlimit(resource.RLIMIT_CORE, (1, 1))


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

    def replaced(self, text, *options, n=1, test="gpr", **k):
        rc, rep, code = self.run_as(text, *options, **k)
        self.assertEqual(rc, 0, rep)
        self.assertEqual(rep["assembly"]["status"], "rewritten")
        self.assertEqual(sum(s["action"] == "replaced" for s in rep["assembly"]["sites"]), n)
        for s in rep["assembly"]["sites"]:
            if s["action"] == "replaced":
                self.assertEqual((s["rule"], s["test"]), ("asm." + s["instruction"], "asm/" + test))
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
        for text in ("shlx %rax, %rbx, %rcx", "shlxl %eax, 8(%rsp), %ecx", ".intel_syntax noprefix\nandn eax, ebx, [rsp+16]",
                     "mulx %gs:8(%rsi), %rax, %rdx", "tzcntw %ax, %bx", "movbe %r15, sym(%rip)", "adoxq %rsp, %rbx",
                     "pdep sym@GOTPCREL(%rip), %rax, %rax", "bzhi %eax, 4(%eax,%ebx,2), %r15d"):
            _, code = self.replaced(text + "\n")
            self.assertFalse([l for l in code.splitlines() if any(g in l for g in GONE)], code)
        self.replaced("shlx %eax, %ebx, %ecx\n", "--32")

    def test_xmm(self):
        def code(text, **k):
            return self.replaced(text + "\n", test="xmm", cpu="x86-64", **k)[1]
        # no frame where none is needed: one register, no stack
        for text in ("movddup %xmm1, %xmm0", "movshdup (%rdi), %xmm0", "pmovzxbd %xmm3, %xmm2", "lddqu (%rax), %xmm9", "palignr $20, %xmm1, %xmm0"):
            self.assertNotIn("rsp", code(text), text)
        self.assertIn("rsp", code("palignr $2, %xmm1, %xmm0"))
        # so .cfi_escape does not matter there
        code(".cfi_startproc\n.cfi_escape 0x0f,3,0x77,0,6\nmovddup %xmm1, %xmm0\n.cfi_endproc")
        # an address that is not aligned faults as before, and only where it did
        self.assertRegex(code("pshufb (%rdi), %xmm1"), r"movdqa +\(%rdi\)")
        self.assertRegex(code("movntdqa (%rdi), %xmm1"), r"movdqa +\(%rdi\)")
        self.assertRegex(code("lddqu (%rdi), %xmm1"), r"movdqu +\(%rdi\)")
        self.assertRegex(code("blendvps %xmm0, 8(%rsp), %xmm1"), r"movdqa +0x[0-9a-f]+\(%rsp\)")
        # the target has some of them
        rc, rep, _ = self.run_as("pshufb %xmm0, %xmm1\n", cpu="core2")
        self.assertEqual((rc, rep), (7, None))
        self.replaced("pshufb %xmm0, %xmm1\npmaxsd %xmm0, %xmm1\n", test="xmm", cpu="core2")
        self.replaced("pshufb %xmm0, %xmm1\n", "--32", test="xmm", cpu="pentium4")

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
        self.file("i/x.h", ".if X\nshlx %rax, %rbx, %rcx\n.endif\n")
        for option in ("--defsym=X=1", "-defsym=X=1"):
            self.replaced('.include "i/x.h"\n', option)
        for args in (["-oout.o", "in.s"], ["-o", "out.o", "--", "in.s"]):
            self.file("in.s", "shlx %rax, %rbx, %rcx\n")
            r = subprocess.run([BIN, *args], cwd=self.d, env={"SWAROG_TARGET_CPU": "ivybridge", "SWAROG_AS": self.fake}, stdin=subprocess.DEVNULL)
            self.assertEqual(r.returncode, 0, args)
            code = subprocess.run(["objdump", "-d", self.d + "/out.o"], check=True, stdout=subprocess.PIPE).stdout.decode()
            self.assertIn("pushf", code)
            self.assertNotIn("shlx", code)
            os.remove(self.d + "/out.o")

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
                          (".byte 0x67\na: shlx %rax, %rbx, %rcx", "may be a prefix"), ("rep\na: shlx %rax, %rbx, %rcx", "may be a prefix"),
                          ("rep bsf %rax, %rbx", "runs it as bsf"), ("rep; bsf %rax, %rbx", "runs it as bsf"),
                          ("rep bsr %rax, %rbx", "written as rep bsr"), ("rep; bsr %rax, %rbx", "written as rep bsr"),
                          (".byte 0xf3\nbsr %rax, %rbx", "written as rep bsr"), ("bextr $0x804, %rax, %rbx", "needs tbm"),
                          ("a: movbe (%rdi), %rax\nret\n.section __ex_table,\"a\"\n.long a - .\n", "in a table"),
                          (".cfi_startproc\n.cfi_def_cfa_register %rcx\nshlx %rsi, %rdi, %rax\n.cfi_endproc", "by a register the replacement needs"),
                          (".cfi_startproc\n.cfi_def_cfa_register %rdx\nmulx %rsi, %rdi, %rbx\n.cfi_endproc", "by a register the replacement needs"),
                          ("vpaddd %ymm0, %ymm1, %ymm2", "needs avx2"), ("vfmadd213ps %xmm0, %xmm1, %xmm2", "needs fma"),
                          ("vpaddd %zmm0, %zmm1, %zmm2", "needs avx512f"), ("kmovw %eax, %k1", "needs avx512f"),
                          ("vpaddd %xmm0, %xmm1, %xmm17", "needs avx512f"), ("sha256rnds2 %xmm1, %xmm2", "needs sha"),
                          ("vpbroadcastd (%rax), %xmm1", "needs avx2"), ("vbroadcastss %xmm0, %xmm1", "needs avx2")):
            rep = self.refused(text + "\n", why)
            self.assertEqual(rep["assembly"]["sites_total"], 1, text)
        for text, why in (("dpps $1, %xmm0, %xmm1", "needs sse4.1"), ("pcmpistri $1, %xmm0, %xmm1", "needs sse4.2"),
                          ("pshufb %mm0, %mm1", "needs ssse3"), ("aesenc %xmm0, %xmm1", "needs aes"), ("crc32l %eax, %esp", "writes the stack pointer"),
                          ("vpshufb %xmm0, %xmm1, %xmm2", "needs avx"), ("pextrd $1, %xmm1, %esp", "writes the stack pointer"),
                          (".byte 0x66,0x0f,0x38,0,0xc1\nnop", "raw bytes"),
                          (".cfi_startproc\n.cfi_escape 0x0f,3,0x77,0,6\nptest %xmm0, %xmm1\n.cfi_endproc", ".cfi_escape"),
                          ("a: pshufb (%rdi), %xmm1\nret\n.section __ex_table,\"a\"\n.long a - .\n", "in a table")):
            self.assertEqual(self.refused(text + "\n", why, cpu="x86-64")["assembly"]["sites_total"], 1, text)
        self.refused("pshufb %xmm0, %xmm1\n", "no SSE2", "--32", cpu="pentium3")

    def test_forms_of_other_encodings(self):
        # the second encoding of pextrw is SSE4.1; crc32 with an EVEX prefix is APX, on a CPU with SSE4.2 too
        _, rep, _ = self.run_as(".byte 0x66,0x0f,0x3a,0x15,0xc0,0\nnop\n", cpu="core2")
        self.assertEqual([(s["instruction"], s["action"]) for s in rep["assembly"]["sites"]], [("pextrw", "refused")])
        self.assertEqual(self.run_as(".byte 0x66,0x0f,0xc5,0xc0,0\nnop\npextrw $1, %xmm0, %eax\n", cpu="core2")[:2], (7, None))
        for text in ("{evex} crc32b %al, %eax", "crc32b %r16b, %eax", "crc32q %r17, %rax", ".byte 0x62,0xf4,0x7c,0x08,0xf0,0xc0\nnop"):
            for cpu in ("haswell", "core2"):
                _, rep, _ = self.run_as(text + "\n", cpu=cpu)
                self.assertEqual([(s["instruction"], s["reason"]) for s in rep["assembly"]["sites"]],
                                 [("crc32", "it is written as raw bytes" if "byte" in text else "it needs apxf and has no replacement in assembly yet")], text)

    def test_native_is_silent(self):
        for text, cpu in (("shlx %rax, %rbx, %rcx\nvpaddd %ymm0, %ymm1, %ymm2", "haswell"),
                          ("vaddps %ymm0, %ymm1, %ymm2\nvpaddd %xmm0, %xmm1, %xmm2\nvbroadcastss (%rax), %ymm1\n"
                           "popcnt %eax, %eax\nmovq %rax, %xmm0\nmovsd (%rax), %xmm0\nmovsl\ncrc32q %rax, %rbx", "ivybridge")):
            rc, rep, _ = self.run_as(text + "\n", cpu=cpu)
            self.assertEqual((rc, rep), (7, None))

    # ---- what makes the whole file stay ----
    def test_files_refused(self):
        site = "shlx %rax, %rbx, %rcx\n"
        hand, pc = "computed: the distances", "instruction pointer"
        for text, why in (("a: " + site + "jmp a+3\n", "points into code"),
                          # an address without exactly one symbol
                          (site + "movbe 0(%rip), %rax\n", pc), (site + "mov OFF(%rip), %rax\n.equ OFF, 8\n", pc),
                          (site + "mov b-a(%rip), %rax\n.data\na: .quad 1\nb:\n", pc),
                          # raw bytes: under a global label; with only a label after them; reached by their address
                          ("ret\n.globl g\ng: .byte 0xeb,5\n.p2align 4\nL: " + site, "raw bytes: its distance"),
                          ("jmp f\nt: .byte 0xeb,0x07\nf: " + site, "raw bytes: its distance"),
                          ("ret\n.globl g\ng: .byte 6,6\n.p2align 4\nL: " + site, "cannot be read"),
                          ("lea t(%rip), %rdx\nret\nt: .byte 0xeb,0x07\n.p2align 4\nf: " + site, "raw bytes: its distance"),
                          ("ret\n.globl g\ng: .byte 0x48,0x8b,5,9,0,0,0\n.p2align 4\n" + site, "raw bytes: its distance"),
                          # computed addresses
                          (site + "mov p(%rip), %rdx\nlea (%rdx,%rdi,8), %rdx\njmp *%rdx\n.section .rodata\np: .quad f\n.text\nf: ret\n", hand),
                          (site + "mov p(%rip), %rdx\ncall *%rdx\n.section .rodata\np: .quad f\n.text\nf: ret\n", hand),
                          (site + "jmp *p(%rip)\n.data\np: .quad f\n.text\nf: ret\n", hand),
                          (site + ".type f,@function\nlea f(%rip), %rax\nadd $8, %rax\npush %rax\nret\nf: ret\n", hand),
                          (site + "call pc\nadd $16, %rdx\njmp *%rdx\npc: mov (%rsp), %rdx\nret\n", hand),
                          (site + "call pc\nmov 16(%rdx), %rdx\nret\npc: mov (%rsp), %rdx\nret\n", hand),
                          (site + "call 1f\n1: pop %rdx\nmov 16(%rdx), %rdx\n", hand),
                          (site + "call g\njmp *%rdx\ng: ret\n", hand),
                          # places the usual hooks do not see
                          ("a: " + site + ".reloc a+2, R_X86_64_PC32, a\n", "by hand (.reloc)"),
                          ("a: " + site + ".section .rodata\n.uleb128 a+3-b\n.text\nb: ret\n", "points into code"),
                          (".text 1\na: " + site + ".text 0\nb: ret\n", "subsections"),
                          (site + "jmp .+5\nnop\n", "points into code"),
                          (".byte 0xeb,0x07\n" + site + "nop\n", "raw bytes: its distance"),
                          ("nop\n.byte 0x75\n.byte 0x07\n" + site, "raw bytes: its distance"),
                          ("jmp a\na: .byte 0x0f,0x84,7,0,0,0\nb: " + site, "raw bytes: its distance"),
                          (site + "lea a(%rip), %rdx\nadd %rax, %rdx\njmp *%rdx\na: nop\n", hand),
                          (site + "call 1f\n1: pop %rdx\nadd $9, %rdx\njmp *%rdx\n", hand),
                          (site + "lea 0(%rip), %rax\n mov 5(%rip), %rax\n", pc),
                          (site + "jmp 0x1234\n", "written as a number"),
                          (site + "nop\n.byte 0x06,0x06\nnop\n", "cannot be read")):
            self.refused(text, why)

    def test_return_addresses(self):
        # An address on the stack is changed, or a distance is counted from it, in ways that are not one
        # instruction beside the call or the ret.
        hand = "computed: the distances"
        site = "pshufb %xmm1, %xmm0\n"
        base = "ret\n.p2align 3\nbase: " + site + "ret\n.p2align 3\nmov $42, %eax\nud2\n"
        get = "f: .type f,@function\nlea base(%rip), %rax\nadd $8, %rax\n"
        self.replaced(get + base, test="xmm", cpu="x86-64")   # so far nothing is wrong with it
        for text in (get + "push %rax\nxor %ecx, %ecx\n" + base,
                     get + "sub $8, %rsp\nmov %rax, (%rsp)\nxor %ecx, %ecx\n" + base,
                     get + "push %rax\njmp 1f\n2: nop\njmp 2b\n1: " + base,
                     get + "push %rax\njmp g\n.globl g\ng: " + base,
                     get + "push %rax\njmp *g@GOTPCREL(%rip)\n" + base,
                     get + "push %rax\ncmp %rdi, %rsi\njne h\n" + base,
                     get.replace("lea", "push %rbp\nmov %rsp, %rbp\nlea") + "mov %rax, 8(%rbp)\nleave\n" + base,
                     # a stack nothing is known about
                     get + "mov (%rdi), %rsp\npush %rax\nxor %ecx, %ecx\n" + base,
                     # the callee moves its return address, there or through a register
                     "f: call g\n" + site + "ret\ng: nop\naddq $5, (%rsp)\nnop\nret\n",
                     "f: call g\n" + site + "ret\ng: mov %rsp, %rdx\nmov (%rdx), %rcx\nadd $5, %rcx\nmov %rcx, (%rdx)\nret\n",
                     "f: call g\n" + site + "ret\ng: pop %rcx\nlea 5(%rcx), %rcx\npush %rcx\nret\n"):
            self.refused(text, hand, cpu="x86-64")
        after = "movl 9(%edx), %eax\nret\n.long 42\n"
        self.replaced("1: " + site + after, "--32", test="xmm", cpu="pentium4")
        for text in ("call t\n" + site + after + "t: endbr32\nmovl (%esp), %edx\nret\n",
                     "call t\n" + site + after + "t: nop\nmovl (%esp), %edx\nret\n",
                     "call t\n" + site + after + "t: pushl %ebx\nmovl 4(%esp), %edx\npopl %ebx\nret\n",
                     "call __x86.get_pc_thunk.dx\n" + site + after,
                     "call 1f\n1: popl %edx\nmovl v, %ecx\n" + site + after + ".data\nv: .long 1\n",
                     "call 1f\n1: popl %edx\nleal v-1b(%edx), %ecx\n" + site + after + "v: .long 42\n",
                     "call 1f\n1: popl %edx\naddl $OFF, %edx\n" + site + "movl (%edx), %eax\nret\n.long 42\n.set OFF, 15\n",
                     "call 1f\n1: nop\npopl %edx\n" + site + after,
                     "call 1f\n1: popl %edx\n" + site + "pushl 9(%edx,%ecx)\npopl %edx\nmovl %edx, %eax\nret\n.long 42\n"):
            self.refused(text, hand, "--32", cpu="pentium4")

    def test_ordinary_functions_are_followed(self):
        # What compilers and authors write all the time, and what the assembler computes.
        site = "pshufb %xmm1, %xmm0\n"
        table = "f: .type f,@function\nlea t(%rip), %rcx\nmov (%rcx), %rax\n.data\nt: .quad f\n.text\n"
        for text in ("push %rbp\nmov %rsp, %rbp\nand $-64, %rsp\nsub $256, %rsp\n" + site + "leave\nret\n",
                     "push %rbx\nsub $40, %rsp\n1: " + site + "dec %rdi\njne 1b\nadd $40, %rsp\npop %rbx\nret\n",
                     "push %rbx\ntest %edi, %edi\nje 2f\n" + site + "2: pop %rbx\nret\n",
                     "mov %rsp, %r11\nsub $88, %rsp\nand $-32, %rsp\n" + site + "mov %r11, %rsp\nret\n",
                     "sub $8, %rsp\n" + site + "add $8, %rsp\njmp g\n.type g,@function\ng: ret\n",
                     site + "jmp memcpy@PLT\n"):
            self.replaced(table + text, test="xmm", cpu="x86-64")
        for text in ("call __x86.get_pc_thunk.bx\naddl $_GLOBAL_OFFSET_TABLE_, %ebx\n",
                     "call 1f\n1: popl %ebx\naddl $_GLOBAL_OFFSET_TABLE_+[.-1b], %ebx\n",
                     "call 1f\n1: popl %ebx\n" + site + "leal v-1b(%ebx), %ecx\n",
                     "call t\n1: " + site + "leal v-1b(%ebx), %ecx\n"):
            n = text.count("pshufb") + 1
            self.replaced("pushl %ebx\n" + text + site + "popl %ebx\nret\nt: endbr32\nmovl (%esp), %ebx\nret\n.section .rodata\nv: .long 1\n",
                          "--32", n=n, test="xmm", cpu="pentium4")

    def test_tables_do_not_matter(self):
        # The same bytes in a table nobody runs, a jump whose distance the assembler computes, and
        # a jump that stays inside its bytes.
        site = "shlx %rax, %rbx, %rcx\n"
        self.replaced(site + "ret\nt: .byte 0xeb,0x07,0x06\n.p2align 4\nf: ret\n")
        self.replaced("jmp f\nt: .byte 0xeb,0x07,0x06\n.p2align 4\nf: " + site)
        self.replaced("jmp f\n.globl t\n.type t,@object\nt: .byte 6,6,0x67\n.p2align 4\nf: " + site)
        # addresses the assembler computes
        self.replaced(site + "jmp *t(,%rax,8)\na: ret\nb: ret\n.section .rodata\nt: .quad a, b\n")
        self.replaced(site + "jmp *foo@GOTPCREL(%rip)\n")
        self.replaced(site + "jmp *%rdx\n")
        self.replaced("call 1f\n1: popl %ebx\nleal t-1b(%ebx), %ebx\nshlx %eax, %ebx, %ecx\nret\n.section .rodata\nt: .long 1\n", "--32")
        self.replaced("call pc\naddl $_GLOBAL_OFFSET_TABLE_, %ebx\nshlx %eax, %ebx, %ecx\nret\npc: movl (%esp), %ebx\nret\n", "--32")
        self.replaced(".byte 0xe9\n.long f-1f\n1: " + site + "f: ret\n")
        self.replaced(".byte 0xeb,0x01,0x90\n" + site)
        self.replaced(site + "lea t(%rip), %rdx\nmov (%rdx,%rax,8), %rdx\nret\n.section .rodata\nt: .quad 1\n")

    def test_code_that_measures_itself(self):
        site = "shlx %rax, %rbx, %rcx\n"
        self.refused("a: " + site + ".if . - a > 8\n" + site + ".endif\n", "does not fit the file")
        self.refused("jrcxz b\n" + site * 9 + "b: ret\n", "does not fit the file")
        self.refused("a: " + site + ".org a + 16\nret\n", "points into code")
        # what is chosen need not be an instruction we replace
        for x, y in (("mov $1, %eax", "mov $0, %eax"), (".byte 0x90", ".byte 0xcc"), ("nop", ""), ("jmp a", "jmp c"), (".p2align 4", ""),
                     (".globl c", ""), (".comm c2,8,8", ".comm c2,16,8"), (".fill 2,1,0x90", ".fill 2,1,0xcc"), (".section .rodata", ""), (".set k, 1", ".set k, 2"),
                     (".data\n.uleb128 1\n.text", ".data\n.uleb128 2\n.text"), ("mov $x, %eax", "mov $y, %eax"), ("jmp 7f\n7:", "nop\n7:")):
            self.refused("a: " + site + "b:\n.if b - a > 16\n" + x + "\n.else\n" + y + "\n.endif\nc: ret\n.quad 0\n", "does not fit the file")

    def test_same_file_in_both_passes(self):
        # Values and labels that only look different the second time.
        site = "pdep %rax, %rbx, %rcx\n"
        self.replaced("f: " + site + ".Ltmp0: jmp .Ltmp0\n" + site + ".Ltmp1: ret\n.size f, .-f\n.data\n.long .Ltmp1-f\n.uleb128 .Ltmp1-f\n.quad .Ltmp0\n", n=2)
        self.replaced(".cfi_startproc\n" + site + "1: jne 1b\nret\n.cfi_endproc\n", "-g")

    def program(self, text, *numbers):
        """What f(...) of the rewritten file returns, or None when the file was left alone."""
        rc, _, _ = self.run_as(".text\n.globl f\n.type f,@function\nf: " + text)
        if rc:
            return None
        self.file("main.c", "#include <stdio.h>\nunsigned long f(unsigned long, unsigned long);\n"
                  "int main(void) { printf(\"%%lx\", f(%s)); return 0; }\n" % ", ".join("%dul" % n for n in numbers))
        r = subprocess.run([os.environ.get("CLANG", "clang-18"), "-no-pie", "-o", "prog", "main.c", "out.o"], cwd=self.d, stderr=subprocess.PIPE)
        self.assertEqual(r.returncode, 0, "link failed:\n" + r.stderr.decode(errors="replace"))
        return subprocess.run([self.d + "/prog"], stdout=subprocess.PIPE, preexec_fn=no_core).stdout.decode()

    def test_programs_are_right_or_left_alone(self):
        s = " shlx %rsi, %rdi, %rax\n"
        self.assertEqual(self.program(s + " ret\n", 1, 4), "10")
        jump = " .p2align 3\nbase:" + s + " ret\n .p2align 3\n mov $42, %eax\n ret\n"
        for right, text, a, b in (
                ("0", "\na:" + s + "b: .if (b - a) > 16\n mov $1, %eax\n .else\n mov $0, %eax\n .endif\n ret\n", 1, 1),
                ("807060504030201", " movbeq OFF(%rip), %rax\n ret\n .byte 0,0,0,0,0,0,0\n .quad 0x0102030405060708\n .equ OFF, 8\n", 0, 0),
                ("10", " nop\n .byte 0x67\nL1:" + s + " ret\n", 1, 4),
                ("7", " lea k(%rip), %rdx\n mov %rdi, %rax\n push %rdx\n ret\n .globl k\nk: .byte 0xeb, 5\nL1:" + s + " ret\n", 7, 4),
                ("2a", " mov p(%rip), %rdx\n lea (%rdx,%rdi,8), %rdx\n jmp *%rdx\n" + jump + ".section .rodata\np: .quad base\n", 1, 4),
                ("2a", " lea base(%rip), %rax\n add $8, %rax\n push %rax\n ret\n" + jump, 1, 4),
                ("10", "\na:" + s + " ret\n .reloc a + 2, R_X86_64_PC32, f\n", 1, 4)):
            self.assertIn(self.program(text, a, b), (None, right), text)

    # ---- hostile or unknown input: the ordinary assembler decides, nothing breaks ----
    def test_hostile(self):
        big = 600 << 20
        for text in ('.incbin "/dev/zero"\n', ".macro m\nm\nm\n.endm\nm\n", ".rept 100000000\nshlx %rax,%rbx,%rcx\n.endr\n",
                     "no such thing\n", '.incbin "/no/such/file"\n', "\x00\x01\xff", ".zero 0x7fffffffffffffff\n"):
            rc, rep, _ = self.run_as(text, limit=big)
            self.assertEqual(rc, 7, text)
            self.assertEqual(rep["assembly"]["status"], "not_read", text)
            self.assertTrue(rep["assembly"]["reason"])
            self.assertNotIn("failed inside", rep["assembly"]["reason"], text)   # an answer, no abort

    def test_no_memory_is_an_answer(self):
        for text in ('.incbin "/dev/zero"\n', ".zero 0x7fffffffffffffff\n"):
            rc, rep, _ = self.run_as(text, limit=600 << 20)
            self.assertEqual((rc, rep["assembly"]["reason"]), (7, "it needs too much memory"))
        with open(self.d + "/large.s", "wb") as f:
            f.truncate(300 << 20)
        env = {"SWAROG_AS": self.fake, "SWAROG_REPORT": self.d}
        self.assertEqual(subprocess.run([BIN, "-o", "x.o", self.d + "/large.s"], env=env, cwd=self.d, stdin=subprocess.DEVNULL, stderr=subprocess.PIPE).returncode, 7)
        with open(self.d + "/large.s", "rb") as f:
            r = subprocess.run([BIN, "-o", "x.o", "-"], env=env, cwd=self.d, stdin=f, stderr=subprocess.PIPE)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"larger than", r.stderr)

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

    def test_questions(self):
        self.assertEqual(self.run_as("shlx %rax, %rbx, %rcx\n", "--version")[0], 7)
        self.replaced("shlx %rax, %rbx, %rcx\n", "-v")

    def test_unwinder_is_told_of_callers_registers(self):
        # 32-bit code has too few registers of its own: %ebx and others are borrowed.
        def frames(text):
            self.replaced(text, "--32")
            return subprocess.run(["objdump", "--dwarf=frames", os.path.join(self.d, "out.o")], check=True, stdout=subprocess.PIPE).stdout.decode()
        site = "pdep %eax, %ecx, %edx\n"
        out = frames(".cfi_startproc\n" + site + "ret\n.cfi_endproc\n")
        self.assertRegex(out, r"(?s)remember_state.*DW_CFA_offset: r3 .*restore_state")
        # %ebx was saved by the function itself: the slot of the replacement holds another value
        out = frames(".cfi_startproc\npushl %ebx\n.cfi_adjust_cfa_offset 4\n.cfi_offset %ebx, -8\n" + site + "popl %ebx\n.cfi_restore %ebx\n.cfi_adjust_cfa_offset -4\nret\n.cfi_endproc\n")
        self.assertEqual(out.count("DW_CFA_offset: r3 "), 1)
        self.refused(".cfi_startproc\npushl %ebp\n.cfi_adjust_cfa_offset 4\n.cfi_offset %ebp, -8\nmovl %esp, %ebp\n.cfi_def_cfa_register %ebp\n" + site + ".cfi_endproc\n",
                     "too few registers", "--32")

    def test_unwinder_follows_a_register_kept_in_another(self):
        # .cfi_register: the caller's %rbx is in a register the replacement borrows
        for site, where, cpu in (("ptest (%rdi), %xmm0", "%rax", "x86-64"), ("pshufb %xmm0, %xmm1", "%xmm2", "x86-64"),
                                 ("pdep %rdx, %rsi, %rdi", "%rax", "ivybridge")):
            for again, n in (("", 1), (".cfi_restore %rbx\n", 0), (".cfi_offset %rbx, -16\n", 0)):
                text = (".cfi_startproc\nmovq %rbx, {0}\n.cfi_register %rbx, {0}\n{2}{1}\nmovq {0}, %rbx\n.cfi_restore %rbx\nret\n.cfi_endproc\n"
                        .format(where, site, again))
                self.replaced(text, test="xmm" if cpu == "x86-64" else "gpr", cpu=cpu)
                out = subprocess.run(["objdump", "--dwarf=frames", os.path.join(self.d, "out.o")], check=True, stdout=subprocess.PIPE).stdout.decode()
                self.assertEqual(len(re.findall(r"(?s)remember_state.*DW_CFA_offset: r3 .*restore_state", out)), n, site + again)
        self.refused(".cfi_startproc\npushq %rbp\n.cfi_adjust_cfa_offset 8\nmovq %rsp, %rbp\n.cfi_def_cfa_register %rbp\nmovq %rbx, %xmm2\n"
                     ".cfi_register %rbx, %xmm2\npshufb %xmm0, %xmm1\n.cfi_endproc\n", "too few registers", cpu="x86-64")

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
        # every other way to name the file or our assembler
        self.file("args", "-c none2.s -o x.o")
        self.file("none2.s", ".globl f\nf: tzcnt %rdi, %rax\n ret\n")
        with open(self.d + "/crlf", "wb") as f:
            f.write(b"-c none2.s\r\n-o x.o\r\n")
        self.file("tabs", "none2.s\t-c\t-o\tx.o")
        self.file("quoted", "-c 'none2.s' -o x.o")
        self.file("nested", "@args\n")
        for a in (["-x", "assembler", "-c", "-", "-o", "x.o"], ["-c", "-o", "x.o", "--", "none2.s"], ["-B/usr/bin", "-c", "none2.s", "-o", "x.o"],
                  ["-B", "/usr/bin", "-c", "none2.s", "-o", "x.o"], ["-integrated-as", "-c", "none2.s", "-o", "x.o"], ["@args"], ["@crlf"], ["@tabs"], ["@quoted"], ["@nested"]):
            with open(self.d + "/none2.s") as f:
                r = subprocess.run([cc, clang, *a], cwd=self.d, env=env, stdin=f, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            self.assertEqual(r.returncode, 0, (a, r.stderr))
            self.assertNotIn("tzcnt", code("x.o"), a)
        r = subprocess.run([cc, clang, "-c", "none2.s", "-o", "y.o"], cwd=self.d, env=dict(env, SWAROG_REPORT="/no/such"), stderr=subprocess.PIPE)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn(b"report", r.stderr)
        # nothing to replace: the second run reads the same standard input
        with open(self.d + "/none.s") as f:
            r = subprocess.run([cc, clang, "-x", "assembler", "-c", "-", "-o", "x.o"], cwd=self.d, env=env, stdin=f, stderr=subprocess.PIPE)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertRegex(code("x.o"), r"<g>:\n.*ret")
        # an assembler that could not write its report ends the call
        os.remove(self.d + "/sw/as/as")
        self.file("sw/as/as", '#!/bin/sh\n: > "$SWAROG_AS_MARK.lost"\nexit 1\n')
        os.chmod(self.d + "/sw/as/as", 0o755)
        r = cc_run("-c", "none2.s", "-o", "y.o")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn(b"a report was lost", r.stderr)
        os.remove(self.d + "/sw/as/as")
        os.symlink(BIN, self.d + "/sw/as/as")
        self.file("got.s", "mov foo@GOTPCREL(%rip), %rax\n")
        self.assertEqual(cc_run("-Wa,-mrelax-relocations=no", "-c", "none2.s", "got.s").returncode, 0)
        self.assertNotIn(b"GOTPCRELX", subprocess.run(["readelf", "-rW", self.d + "/got.o"], stdout=subprocess.PIPE).stdout)
        r = cc_run("-c", "missing.S", "-o", "x.o")
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(r.stderr.count(b"missing.S"), 1)
        self.assertFalse([n for n in os.listdir(self.d) if n.startswith("swarog-cc.")])


if __name__ == "__main__":
    unittest.main()
