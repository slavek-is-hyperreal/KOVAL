#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Which blocks of inline assembly the pass replaces, refuses and reports (group inline).
Needs PLUGIN, OPT and CLANG. The blocks are LLVM IR as clang and rustc write it."""
import json, os, subprocess, tempfile, unittest

PLUGIN, OPT, CLANG = os.environ["PLUGIN"], os.environ["OPT"], os.environ["CLANG"]
HEAD64 = 'target triple = "x86_64-unknown-linux-gnu"\ntarget datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"\n'
HEAD32 = 'target triple = "i386-unknown-linux-gnu"\ntarget datalayout = "e-m:e-p:32:32-p270:32:32-p271:32:32-p272:64:64-i128:128-f64:32:64-f80:32-n8:16:32-S128"\n'
CLOBBERS = "~{dirflag},~{fpsr},~{flags}"


def block(ret, text, constraints, args, kind=""):
    """One function with one block. args: "i32 %a, i32 %b" """
    params = ", ".join(a.split(" elementtype")[0] + " %" + a.split("%")[1] if "elementtype" in a else a for a in args.split(", ") if "%" in a).replace("(", "")
    c = ",".join(x for x in (constraints, CLOBBERS) if x)
    call = 'call %s asm %s "%s", "%s"(%s)' % (ret, kind, text, c, args)
    return "define %s @f(%s) {\n%s%s\nret %s\n}\n" % (ret, params, "" if ret == "void" else "%r = ", call, "void" if ret == "void" else ret + " %r")


class Inline(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def run_pass(self, ir, cpu="x86-64", head=HEAD64, env=None, features=""):
        """(the IR after the pass, the member inline_assembly of the report or None)"""
        rep = tempfile.mkdtemp(dir=self.d)
        e = {"PATH": os.environ["PATH"], "SWAROG_TARGET_CPU": cpu, "SWAROG_REPORT": rep}
        if features:
            e["SWAROG_TARGET_FEATURES"] = features
        e.update(env or {})
        r = subprocess.run([OPT, "-load-pass-plugin=" + PLUGIN, "-passes=swarog-lower", "-S", "-o", "-", "-"], input=(head + ir).encode(),
                           env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.assertEqual(r.returncode, 0, r.stderr.decode() + ir)
        [f] = os.listdir(rep)
        with open(os.path.join(rep, f)) as g:
            return r.stdout.decode(), json.load(g).get("inline_assembly")

    def replaced(self, ir, instruction, **k):
        out, rep = self.run_pass(ir, **k)
        self.assertEqual([(s["instruction"], s["action"], s["rule"], s["test"]) for s in rep["sites"]],
                         [(instruction, "replaced", "inline." + instruction, "inline/equal")], ir)
        self.assertEqual((rep["sites"][0]["function"], rep["sites_total"]), ("f", 1))
        self.assertNotIn(instruction, "".join(l for l in out.splitlines() if " asm " in l))
        return out

    def refused(self, ir, instruction, why, **k):
        """Nothing changes, and the report says why."""
        out, rep = self.run_pass(ir, **k)
        self.assertEqual([(s["instruction"], s["action"]) for s in rep["sites"]], [(instruction, "refused")], ir)
        self.assertIn(why, rep["sites"][0]["reason"], ir)
        blocks = [[" ".join(l.split()) for l in x.splitlines() if " asm " in l] for x in (out, ir)]
        self.assertEqual(blocks[0], blocks[1])
        return rep

    # ---- what compilers write ----
    def test_forms_of_clang_and_rustc(self):
        k = "sideeffect alignstack inteldialect"
        for ret, text, c, args, kind, name in (
                ("i32", "lzcntl $1, $0", "=r,rm,~{cc}", "i32 %a", "", "lzcnt"),
                ("i32", "lzcnt ${0:k}, ${1:k}", "=&r,r", "i32 %a", "inteldialect", "lzcnt"),
                ("i64", "pext ${0:q}, ${1:q}, ${2:q}", "=&r,r,r,~{memory}", "i64 %a, i64 %b", k, "pext"),
                ("i64", "pext $2, $1, $0", "=r,r,rm", "i64 %a, i64 %b", "sideeffect", "pext"),
                ("i32", "movbe ${0:k}, dword ptr [${1:q}]", "=&r,r,~{memory}", "ptr %p", k, "movbe"),
                ("i32", "crc32 ${0:k}, ${2}", "=&r,0,q,~{memory}", "i32 %a, i8 %b", k, "crc32"),
                ("i32", "crc32b $1, $0", "=r,rm,0", "i8 %b, i32 %a", "", "crc32"),
                ("void", "movbe $1, $0", "=*m,r", "ptr elementtype(i32) %p, i32 %a", "", "movbe"),
                ("i32", "\\09tzcntl\\09$1, $0\\0A\\09", "=r,r", "i32 %a", "", "tzcnt"),
                ("i64", "TZCNT $1, $0;", "=r,r", "i64 %a", "", "tzcnt"),
                ("<2 x i64>", "pshufb $1, $0", "=x,x,0", "<2 x i64> %a, <2 x i64> %b", "", "pshufb"),
                ("<4 x float>", "pshufb ${0:x}, ${1:x}", "={xmm3},{xmm4},0", "<4 x float> %a, <4 x float> %b", "inteldialect", "pshufb")):
            self.replaced(block(ret, text, c, args, kind), name)
        self.replaced(block("i32", "shlx $2, $1, $0", "=r,r,r", "i32 %a, i32 %b"), "shlx", head=HEAD32, cpu="pentium-m")

    def test_what_the_block_promises_is_kept(self):
        out = self.replaced(block("i64", "pext $2, $1, $0", "=r,r,r,~{memory}", "i64 %a, i64 %b", "sideeffect"), "pext")
        empty = [l for l in out.splitlines() if ' asm sideeffect ""' in l]
        self.assertEqual(len(empty), 2, out)
        self.assertTrue(all("~{memory}" in l for l in empty))
        out = self.replaced(block("i32", "lzcnt $1, $0", "=r,r", "i32 %a"), "lzcnt")
        self.assertNotIn("sideeffect", out)
        self.assertNotIn("~{memory}", out)
        # nothing the optimizer could compute beforehand or drop
        ir = block("i32", "tzcnt $1, $0", "=r,r", "i32 %a", "sideeffect").replace("(i32 %a)\nret", "(i32 8)\nret i32 0 ;")
        out, _ = self.run_pass(ir)
        r = subprocess.run([OPT, "-O2", "-S"], input=out.encode(), stdout=subprocess.PIPE, check=True).stdout.decode()
        self.assertIn("asm sideeffect", r)

    # ---- what stays ----
    def test_refused(self):
        for ret, text, c, args, kind, name, why in (
                ("i32", "lzcnt $1, $0\\0Aadd $1, $0", "=r,r", "i32 %a", "", "lzcnt", "more than one instruction"),
                ("i32", "xor $0, $0; lzcnt $1, $0", "=r,r", "i32 %a", "", "lzcnt", "more than one instruction"),
                ("i32", "1: lzcnt $1, $0", "=r,r", "i32 %a", "", "lzcnt", "names a register"),
                ("i32", "lzcnt $1, $0 # x", "=r,r", "i32 %a", "", "lzcnt", "more than an instruction"),
                ("i32", "lzcnt %eax, $0", "=r,{eax}", "i32 %a", "", "lzcnt", "names a register"),
                ("i32", "lzcnt 4($1), $0", "=r,r", "ptr %p", "", "lzcnt", "names a register or an address"),
                ("i32", "lzcnt $0, $1", "=r,r", "i32 %a", "", "lzcnt", "does not write the result"),
                ("i32", "lzcnt $1, $0", "={@ccc},r,r", "i32 %a, i32 %b", "", "lzcnt", "flag"),
                ("{ i32, i32 }", "lzcnt $1, $0", "=r,=r", "", "", "lzcnt", "more than one result"),
                ("i32", "lzcnt $1, $0", "=r,r,r", "i32 %a, i32 %b", "", "lzcnt", "does not appear"),
                ("i32", "lzcnt $0, $0", "=r", "", "", "lzcnt", "nothing was put into"),
                # widths: the text decides what the instruction reads
                ("i32", "lzcnt $1, $0", "=r,r", "i64 %a", "", "lzcnt", "reads 32"),
                ("i64", "lzcnt $1, $0", "=r,r", "i32 %a", "", "lzcnt", "reads 64"),
                ("i64", "lzcnt ${0}, ${1:q}", "=r,r", "i32 %a", "inteldialect", "lzcnt", "more bits than the operand has"),
                ("i32", "lzcntq $1, $0", "=r,r", "i32 %a", "", "lzcnt", "another one than the register's"),
                ("i64", "lzcnt ${1:w}, ${0:w}", "=r,r", "i64 %a", "", "lzcnt", "part of the result"),
                ("i32", "lzcnt ${1:h}, $0", "=r,r", "i32 %a", "", "lzcnt", "names a register of 0"),
                ("i32", "lzcnt $1, $0", "=r,*m", "ptr elementtype(i64) %p", "", "lzcnt", "another size"),
                ("i8", "lzcnt $1, $0", "=q,q", "i8 %a", "", "lzcnt", "no form of this size"),
                ("i32", "crc32 ${0:k}, qword ptr [$2]", "=r,0,r", "i32 %a, ptr %p", "inteldialect", "crc32", "no form of this size"),
                ("i32", "crc32 $1, $0", "=r,m,0", "i8 %b, i32 %a", "", "crc32", "size of the instruction"),
                ("i32", "crc32b $1, $0", "=r,q", "i8 %b", "", "crc32", "nothing was put into"),
                ("i32", "rorx $$x, $1, $0", "=r,r", "i32 %a", "", "rorx", "names a register or an address"),
                ("i32", "rorx $2, $1, $0", "=r,r,r", "i32 %a, i32 %b", "", "rorx", "immediate"),
                ("i32", "rorx $$256, $1, $0", "=r,r", "i32 %a", "", "rorx", "fit into a byte"),
                ("i32", "movbe $1, $0", "=r,r", "i32 %a", "", "movbe", "memory operand"),
                ("<2 x i64>", "pshufb $1, $0", "=x,*m,0", "ptr elementtype(<2 x i64>) %p, <2 x i64> %a", "", "pshufb", "xmm operand that is not a register"),
                ("<2 x i64>", "pshufb $1, $0", "=x,x", "<2 x i64> %a", "", "pshufb", "nothing was put into"),
                ("double", "pabsb $1, $0", "=x,x", "double %a", "", "pabsb", "not a vector of 128"),
                # no replacement
                ("<8 x i32>", "vpaddd $1, $1, $0", "=x,x", "<8 x i32> %a", "", "vpaddd", "needs avx"),
                ("<2 x i64>", "ptest $1, $0", "=x,x,0", "<2 x i64> %a, <2 x i64> %b", "", "ptest", "no replacement in inline assembly"),
                ("<4 x float>", "roundps $$1, $1, $0", "=x,x", "<4 x float> %a", "", "roundps", "no replacement"),
                ("i32", "rep; bsr $1, $0", "=r,r", "i32 %a", "", "rep bsr", ""),
                ("i32", "rep bsf $1, $0", "=r,r", "i32 %a", "", "rep bsf", "another result for 0"),
                ("i32", ".byte 0xf3,0x0f,0xbd,0xc0", "={eax},{eax}", "i32 %a", "", "", "not read: raw bytes")):
            if name == "rep bsr":
                text = "rep bsr $1, $0"
            with self.subTest(text=text, constraints=c):
                self.refused(block(ret, text, c, args, kind), name, why)
        # __seg_fs: "(%1)" reads plain memory, a load through the pointer would not
        for c, a in (("=r,r", "ptr addrspace(257) %p"), ("=r,*m", "ptr addrspace(257) elementtype(i32) %p")):
            self.refused('define i32 @f(ptr addrspace(257) %%p) {\n%%r = call i32 asm "movbe %s, $0", "%s"(%s)\nret i32 %%r\n}\n'
                         % ("($1)" if "m" not in c else "$1", c, a), "movbe", "another segment")
        x32 = HEAD64.replace("linux-gnu", "linux-gnux32").replace("e-m:e-", "e-m:e-p:32:32-")
        self.refused(block("i32", "movbe ($1), $0", "=r,r", "ptr %p"), "movbe", "x32", head=x32)
        # mulx writes two registers
        self.refused(block("{ i64, i64 }", "mulx $2, $1, $0", "=r,=r,r,{dx}", "i64 %a, i64 %b"), "mulx", "no replacement")

    def test_width_and_encoding_decide(self):
        # the same name in AVX, AVX2 and AVX-512: an Ivy Bridge has the first only
        def one(text, c="", args="", ret="void", cpu="ivybridge", kind=""):
            _, rep = self.run_pass(block(ret, text, c, args, kind), cpu=cpu)
            return rep["kept"], [(s["instruction"], s["reason"].split(";")[0]) for s in rep["sites"]]
        avx2, avx512 = "it needs avx2", "it needs avx512f"
        y, x, z = "<8 x i32>", "<4 x i32>", "<16 x i32>"
        self.assertEqual(one("vpaddd $1, $1, $0", "=x,x", y + " %a", y), (0, [("vpaddd", avx2)]))
        self.assertEqual(one("vpaddd $1, $1, $0", "=x,x", x + " %a", x), (1, []))
        self.assertEqual(one("vpaddd ${1:t}, ${1:t}, ${0:t}", "=x,x", x + " %a", x), (0, [("vpaddd", avx2)]))
        self.assertEqual(one("vpaddd %ymm1, %ymm1, %ymm0", "~{xmm0}"), (0, [("vpaddd", avx2)]))
        self.assertEqual(one("vpaddd xmm0, xmm1, xmm1\\0Avpaddd ymm0, ymm1, ymm1", "~{xmm0}", kind="inteldialect"), (0, [("vpaddd", avx2)]))
        self.assertEqual(one("vaddps %ymm1, %ymm1, %ymm0", "~{xmm0}"), (1, []))
        self.assertEqual(one("vpaddd $1, $1, $0", "=v,v", z + " %a", z, cpu="haswell"), (0, [("vpaddd", avx512)]))
        for text in ("vpaddd %xmm1, %xmm1, %xmm0 {%k1}", "vpaddd (%rax){1to4}, %xmm1, %xmm0", "vpaddd %xmm17, %xmm1, %xmm0", "{evex} vpaddd %xmm1, %xmm1, %xmm0"):
            self.assertEqual(one(text, "~{xmm0}", cpu="haswell"), (0, [("vpaddd", avx512 + "+avx512vl")]), text)
        self.assertEqual(one("vbroadcastss %xmm1, %xmm0", "~{xmm0}")[1], [("vbroadcastss", "some of its forms need avx2")])
        self.assertEqual(one("pextrw $$1, %xmm0, %eax", "~{eax}", cpu="x86-64"), (1, []))
        _, rep = self.run_pass('module asm "f: vpaddd %ymm1, %ymm1, %ymm0"\nmodule asm "g: vpaddd %xmm1, %xmm1, %xmm0"\n', cpu="ivybridge")
        self.assertEqual([s["instruction"] for s in rep["sites"]], ["vpaddd"])

    def test_text_that_is_read_or_said_not_to_be(self):
        ir = lambda text, kind="": block("i32", text, "=r,r", "i32 %a", kind)
        # the two syntaxes in one text, as clang writes them
        both = "tzcnt$(l $1, $0$| $0, $1$)"
        self.assertIn("cttz", self.replaced(ir(both), "tzcnt"))
        self.assertIn("cttz", self.replaced(ir(both, "inteldialect"), "tzcnt"))
        self.refused(ir("/* x */ tzcnt $1, $0"), "tzcnt", "it needs bmi")
        self.refused(ir("nop // tzcnt\\0A{disp32} tzcnt ($1), $0"), "tzcnt", "it needs bmi")
        self.refused(ir("a${:uid}: tzcnt $1, $0"), "tzcnt", "it needs bmi")
        for text in (".long 0xc0bc0ff3", ".word 0xbcf3", ".quad 0", ".insn 0xf30fbc", ".byte 0xf3,0x0f,0xbc,0xc0\\0A.pushsection .x\\0A.popsection",
                     "\\22tzcnt\\22 $1, $0", "tz$$cnt $1, $0", ".include \\22x\\22"):
            self.refused(ir(text), "", "not read: ", cpu="haswell")
        # data in another section is data
        _, rep = self.run_pass(ir("nop\\0A.pushsection .rodata\\0A.byte 1\\0A.popsection\\0Anop"))
        self.assertEqual((rep["kept"], rep["sites"]), (1, []))
        # a character that would be cut
        _, rep = self.run_pass(ir("tzcnt $1, $0 # " + "x" * 184 + "\\C4\\85\\C4\\85"))
        self.assertEqual(rep["sites"][0]["instruction"], "tzcnt")
        self.assertTrue(rep["sites"][0]["text"].isascii())

    def test_the_target_decides(self):
        ir = block("i32", "lzcnt $1, $0", "=r,r", "i32 %a")
        out, rep = self.run_pass(ir, cpu="haswell")
        self.assertEqual(rep, {"kept": 1, "sites_total": 0, "sites": []})
        self.assertIn("lzcnt", out)
        self.replaced(ir, "lzcnt", cpu="haswell", env={"SWAROG_LOWER_ALL": "1"})
        _, rep = self.run_pass(block("i32", "bswap $0", "=r,0", "i32 %a"))
        self.assertEqual(rep["kept"], 1)
        _, rep = self.run_pass("define void @f() {\nret void\n}\n")
        self.assertIsNone(rep)
        # empty blocks are barriers, not assembly
        _, rep = self.run_pass(block("i32", "", "=r,0", "i32 %a"))
        self.assertIsNone(rep)
        # a function compiled without SSE2
        self.refused(block("<2 x i64>", "pabsb $1, $0", "=x,x", "<2 x i64> %a"), "pabsb", "no SSE2", cpu="i686", features="-sse2,+sse", head=HEAD32)

    def test_two_blocks_and_callers(self):
        ir = ('define internal i32 @w(i32 %a) alwaysinline {\n%r = call i32 asm "popcnt $1, $0", "=r,r"(i32 %a)\nret i32 %r\n}\n'
              "define i32 @g(i32 %a) {\n%r = call i32 @w(i32 %a)\nret i32 %r\n}\n"
              "define i32 @h(i32 %a) {\n%r = call i32 @w(i32 %a)\nret i32 %r\n}\n")
        _, rep = self.run_pass(ir)
        self.assertEqual(sorted(s["function"] for s in rep["sites"]), ["g (via w)", "h (via w)"])

    def test_assembly_outside_functions(self):
        _, rep = self.run_pass('module asm "f: shlx %eax, %ebx, %ecx"\nmodule asm " vpaddd %ymm0, %ymm1, %ymm2"\nmodule asm " ret"\n')
        self.assertEqual([(s["instruction"], s["action"], "outside functions" in s["reason"]) for s in rep["sites"]],
                         [("shlx", "refused", True), ("vpaddd", "refused", True)])

    def test_the_place(self):
        with open(self.d + "/a.c", "w") as f:
            f.write('unsigned f(unsigned x) {\n  unsigned r;\n  __asm__("lzcnt %1, %0" : "=r"(r) : "r"(x) : "cc");\n  return r;\n}\n')
        for flags, line in ((["-gline-tables-only"], 3), ([], 0)):
            rep = tempfile.mkdtemp(dir=self.d)
            subprocess.run([CLANG, "-O2", *flags, "-c", "a.c", "-o", "a.o", "-fpass-plugin=" + PLUGIN], cwd=self.d, check=True,
                           env={"PATH": os.environ["PATH"], "SWAROG_TARGET_CPU": "ivybridge", "SWAROG_REPORT": rep})
            [n] = os.listdir(rep)
            with open(os.path.join(rep, n)) as g:
                [s] = json.load(g)["inline_assembly"]["sites"]
            self.assertEqual((s["file"], s["line"], s["function"], s["text"]), ("a.c", line, "f", "lzcnt $1, $0"))
            self.assertTrue(s["constant_time"])


if __name__ == "__main__":
    unittest.main()
