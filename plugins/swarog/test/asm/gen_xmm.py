#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Cases for SSE3 to SSE4.2 on xmm registers; the same output as gen.py.

    gen_xmm.py 64|32 <directory>
"""
import itertools, os, random, sys

BITS = int(sys.argv[1])
OUT = sys.argv[2]
rnd = random.Random(20261225)
LOW = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"]
P = "e" if BITS == 32 else "r"
XREGS = [0, 1, 2, 7] + ([8, 15] if BITS == 64 else [])


def g(i, w):
    if i < 8:
        return "%" + {16: "", 32: "e", 64: "r"}[w] + LOW[i]
    return "%r" + str(i) + {16: "w", 32: "d", 64: ""}[w]


def a(i):
    return g(i, BITS)


def x(i):
    return "%%xmm%d" % i


# (text, base, index, scale, displacement, how); how: 0 plain, 1 gs, 2 symbol
MEMS = [("(%s)" % a(0), 0, -1, 0, 0, 0), ("-32(%s)" % a(5), 5, -1, 0, -32, 0), ("48(%s)" % a(1), 1, -1, 0, 48, 0),
        ("0x1230(%s,%s,4)" % (a(2), a(1)), 2, 1, 4, 0x1230, 0), ("0(%s,%s,1)" % (a(6), a(7)), 6, 7, 1, 0, 0),
        ("16(%s)" % a(4), 4, -1, 0, 16, 0), ("32(%s,%s,8)" % (a(4), a(3)), 4, 3, 8, 32, 0),
        ("asm_buffer+64" + ("(%rip)" if BITS == 64 else ""), -1, -1, 0, 64, 2)]
if BITS == 64:
    MEMS += [("-128(%rsp)", 4, -1, 0, -128, 0), ("%gs:48(%rcx)", 1, -1, 0, 48, 1), ("32(%r13,%r9,2)", 13, 9, 2, 32, 0)]
cases = []


def add(text, mem=None, size=0):
    cases.append((text, mem, size))


def pairs():
    return list(itertools.product(XREGS, XREGS))


def two(m, size=16, pre="", regs=None):
    """m src, dst with a register and with memory of size bytes"""
    for d, s in regs or pairs():
        add("%s %s%s, %s" % (m, pre, x(s), x(d)))
    for mem in MEMS:
        for d in (0, 1, 7):
            add("%s %s%s, %s" % (m, pre, mem[0], x(d)), mem, size)


def some(n=4):
    r = rnd.choice(XREGS)
    return [(r, r)] + [(rnd.choice(XREGS), rnd.choice(XREGS)) for _ in range(n - 1)]


for m in ("addsubps addsubpd haddps haddpd hsubps hsubpd movshdup movsldup pshufb phaddw phaddd phaddsw phsubw phsubd phsubsw "
          "pmaddubsw pmulhrsw psignb psignw psignd pabsb pabsw pabsd packusdw pcmpeqq pmaxsb pmaxsd pmaxud pmaxuw pminsb "
          "pminsd pminud pminuw pmuldq pmulld ptest pcmpgtq phminposuw").split():
    two(m)
two("movddup", 8)
for m in ("blendvps", "blendvpd", "pblendvb"):
    two(m, pre="%xmm0, ")
for m, size in (("bw", 8), ("bd", 4), ("bq", 2), ("wd", 8), ("wq", 4), ("dq", 8)):
    two("pmovsx" + m, size)
    two("pmovzx" + m, size)
for m in ("lddqu", "movntdqa"):
    for mem in MEMS:
        for d in (0, 1, 7):
            add("%s %s, %s" % (m, mem[0], x(d)), mem, 16)
for m, imms, size in (("palignr", list(range(34)) + [128, 255], 16), ("blendps", range(16), 16), ("blendpd", range(4), 16),
                      ("pblendw", [0, 1, 2, 0x55, 0xaa, 0x0f, 0xf0, 0x80, 0xff] + list(range(3, 255, 17)), 16),
                      ("mpsadbw", range(8), 16), ("insertps", range(256), 4),
                      ("roundps", range(16), 16), ("roundpd", range(16), 16), ("roundss", range(16), 4), ("roundsd", range(16), 8)):
    for i in imms:
        for d, s in some(12 if m.startswith("round") else 4):
            add("%s $%d, %s, %s" % (m, i, x(s), x(d)))
        for mem in rnd.sample(MEMS, 3):
            add("%s $%d, %s, %s" % (m, i, mem[0], x(rnd.choice([0, 1, 7]))), mem, size)
GREGS = [0, 1, 2, 3, 5, 6, 7] + ([8, 13] if BITS == 64 else [])
for m, n, size, w in (("pextrb", 16, 1, 32), ("pextrd", 4, 4, 32), ("pextrq", 2, 8, 64), ("extractps", 4, 4, 32), ("pextrw", 8, 2, 0)):
    if w == 64 and BITS == 32:
        continue
    for i in list(range(n)) + [n, 255]:
        for r in GREGS if w else []:
            add("%s $%d, %s, %s" % (m, i, x(rnd.choice(XREGS)), g(r, w)))
        for mem in rnd.sample(MEMS, 5):
            add("%s $%d, %s, %s" % (m, i, x(rnd.choice(XREGS)), mem[0]), mem, size)
for m, n, size, w in (("pinsrb", 16, 1, 32), ("pinsrd", 4, 4, 32), ("pinsrq", 2, 8, 64)):
    if w == 64 and BITS == 32:
        continue
    for i in list(range(n)) + [n, 255]:
        for r in GREGS + [4]:
            add("%s $%d, %s, %s" % (m, i, g(r, w), x(rnd.choice(XREGS))))
        for mem in rnd.sample(MEMS, 5):
            add("%s $%d, %s, %s" % (m, i, mem[0], x(rnd.choice(XREGS))), mem, size)
BYTES = "%al %cl %dl %bl %ah %ch %dh %bh".split() + ("%sil %dil %bpl %r8b %r13b".split() if BITS == 64 else [])
for d in GREGS:
    for s in BYTES:
        if d < 8 or s[2] != "h":
            add("crc32b %s, %s" % (s, g(d, 32)))
        if BITS == 64 and s[2] != "h":
            add("crc32b %s, %s" % (s, g(d, 64)))
    for w, l in ((16, "w"), (32, "l")) + (((64, "q"),) if BITS == 64 else ()):
        for s in GREGS + [4]:
            add("crc32%s %s, %s" % (l, g(s, w), g(d, 64 if w == 64 else 32)))
        for mem in rnd.sample(MEMS, 4):
            add("crc32%s %s, %s" % (l, mem[0], g(d, 64 if w == 64 else 32)), mem, w // 8)
    for mem in rnd.sample(MEMS, 4):
        add("crc32b %s, %s" % (mem[0], g(d, 32)), mem, 1)

with open(os.path.join(OUT, "cases.s"), "w") as f:
    f.write("\t.text\n")
    # Every case is entered by a jump, with a stack pointer of any value: (%rsp) is no return address.
    f.write("@P@enter:\tmovq asm_state+32(%rip), %rsp\n\tjmp *@P@cases(,%rax,8)\n" if BITS == 64 else
            "@P@enter:\tmovl asm_state+16, %esp\n\tjmp *@P@cases(,%eax,4)\n")
    # And left by one way: a case may write to the top of its stack, and a jump to another file right after that
    # looks like a function that ends by jumping to an address of its own.
    f.write("@P@done:\txchg %{0}, @P@spare\n\txchg %{0}, @P@spare\n\tjmp asm_done\n".format("rsp" if BITS == 64 else "esp")
            .replace("spare", "spare(%rip)" if BITS == 64 else "spare"))
    for i, c in enumerate(cases):
        f.write("@P@%d:\tnop\n\t%s\n\tjmp @P@done\n" % (i, c[0]))  # nop: see gen.py
    f.write("\t.section .rodata\n\t.p2align 3\n\t.globl @P@cases\n@P@cases:\n")
    for i in range(len(cases)):
        f.write("\t%s @P@%d\n" % (".quad" if BITS == 64 else ".long", i))
    f.write("\t.data\n\t.p2align 3\n@P@spare:\t.quad 0\n")
    f.write("\t.section .note.GNU-stack,\"\",@progbits\n")
with open(os.path.join(OUT, "cases.h"), "w") as f:
    f.write("#define CASES %d\nstatic const struct Case cases[CASES] = {\n" % len(cases))
    for t, m, size in cases:
        _, b, i, s, d, how = m or ("", -1, -1, 0, 0, 0)
        f.write('{"%s", 0, 0, %d, %d, %d, %d, %d, %d, %d},\n' % (t, 1 if m else 0, b, i, s, d, how, size))
    f.write("};\n")
print(len(cases))
