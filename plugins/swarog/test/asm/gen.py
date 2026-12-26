#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Cases for the equivalence test of swarog-as: every rule of layer asm in every size and
operand form, over the registers that matter (equal ones, implied ones, the stack pointer).

    gen.py 64|32 <directory>

writes cases.s (one instruction per case, assembled once natively and once by swarog-as, with
another prefix P) and cases.h (what the runner needs to know about each case). Deterministic.
"""
import itertools, os, random, sys

BITS = int(sys.argv[1])
OUT = sys.argv[2]
rnd = random.Random(20261225)
LOW = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"]
CF, PF, AF, ZF, SF, OF = 1, 4, 0x10, 0x40, 0x80, 0x800
N = 16 if BITS == 64 else 8
SP = 4


def reg(i, w):
    if i < 8:
        return "%" + {16: "", 32: "e", 64: "r"}[w] + LOW[i]
    return "%r" + str(i) + {16: "w", 32: "d", 64: ""}[w]


def mems():
    """(text, base, index, scale, displacement, how); how: 0 plain, 1 gs, 2 symbol, 3 32-bit address."""
    ptr = BITS
    r = lambda i: reg(i, ptr)
    out = []
    some = [0, 1, 2, 3, 5, 6, 7] + ([8, 13, 12] if BITS == 64 else [])
    for b in some:
        out.append(("%d(%s)" % (-24, r(b)), b, -1, 0, -24, 0))
    for b, i, s in [(0, 1, 4), (1, 0, 1), (2, 1, 8), (3, 3, 2), (6, 7, 1), (5, 2, 4), (1, 1, 1), (7, 6, 8)]:
        out.append(("0x1234(%s,%s,%d)" % (r(b), r(i), s), b, i, s, 0x1234, 0))
    for d in (0, 8, 64, 400) + ((-8, -128, -72) if BITS == 64 else ()):
        out.append(("%d(%s)" % (d, r(SP)), SP, -1, 0, d, 0))
    for i, s in [(0, 1), (1, 8), (2, 4), (5, 2)]:
        out.append(("16(%s,%s,%d)" % (r(SP), r(i), s), SP, i, s, 16, 0))
    out.append(("asm_buffer+64" + ("(%rip)" if BITS == 64 else ""), -1, -1, 0, 64, 2))
    if BITS == 64:
        for b in (0, 1, 8):
            out.append(("%%gs:40(%s)" % r(b), b, -1, 0, 40, 1))
        out.append(("%%gs:8(%s,%s,2)" % (r(6), r(1)), 6, 1, 2, 8, 1))
        out.append(("12(%eax)", 0, -1, 0, 12, 3))
        out.append(("12(%ecx,%edx,4)", 1, 2, 4, 12, 3))
    return out


cases = []  # text, width, undefined flags, mem or None, memory width


def add(text, w, undef=0, mem=None):
    cases.append((text, w, undef, mem))


def regs(count, sp_last=True):
    """Register numbers: destinations first (never the stack pointer)."""
    base = [0, 1, 2, 3, 5, 6] + ([8, 13] if BITS == 64 else [7])
    src = base + [SP]
    if count == 2:
        yield from itertools.product(base, src)
    else:
        full = list(itertools.product(base, src, src))
        few = [t for t in full if len(set(t)) < 3 or 1 in t or SP in t]
        yield from few
        yield from rnd.sample(full, 40)
    if BITS == 64:
        for _ in range(16):
            yield tuple(rnd.choice([r for r in range(16) if r != SP]) for _ in range(count))


def suffix(w):
    return {16: "w", 32: "l", 64: "q"}[w]


W = [32, 64] if BITS == 64 else [32]
W16 = [16] + W
M = mems()
FEW = [0, 1, 2, 5] + ([8, 13] if BITS == 64 else [6])
for w in W:
    s = suffix(w)
    R = lambda i: reg(i, w)
    for m in ("shlx", "shrx", "sarx", "bextr", "bzhi"):
        u = {"bextr": AF | SF | PF, "bzhi": AF | PF}.get(m, 0)
        for d, a, c in regs(3):
            add("%s%s %s, %s, %s" % (m, s, R(c), R(a), R(d)), w, u)
        for mem in M:
            for d, c in itertools.product(FEW, FEW + [SP]):
                add("%s%s %s, %s, %s" % (m, s, R(c), mem[0], R(d)), w, u, mem)
    for m in ("andn", "pdep", "pext"):
        u = AF | PF if m == "andn" else 0
        for d, a, b in regs(3):
            add("%s%s %s, %s, %s" % (m, s, R(b), R(a), R(d)), w, u)
        for mem in M:
            for d, a in itertools.product(FEW, FEW + [SP]):
                add("%s%s %s, %s, %s" % (m, s, mem[0], R(a), R(d)), w, u, mem)
    for d, l, a in regs(3):
        if l != SP:
            add("mulx%s %s, %s, %s" % (s, R(a), R(l), R(d)), w)
    for mem in M:
        for d, l in itertools.product(FEW, FEW):
            add("mulx%s %s, %s, %s" % (s, mem[0], R(l), R(d)), w, 0, mem)
    for imm in (0, 1, 13, 31, 32, 63, 64, 255):
        for d, a in regs(2):
            add("rorx%s $%d, %s, %s" % (s, imm, R(a), R(d)), w)
        for mem in M:
            add("rorx%s $%d, %s, %s" % (s, imm, mem[0], R(rnd.choice(FEW))), w, 0, mem)
    for m, u in (("blsr", AF | PF), ("blsi", AF | PF), ("blsmsk", AF | PF), ("adcx", 0), ("adox", 0)):
        for d, a in regs(2):
            add("%s%s %s, %s" % (m, s, R(a), R(d)), w, u)
        for mem in M:
            for d in FEW:
                add("%s%s %s, %s" % (m, s, mem[0], R(d)), w, u, mem)
for w in W16:
    s = suffix(w)
    R = lambda i: reg(i, w)
    for m, u in (("lzcnt", OF | SF | PF | AF), ("tzcnt", OF | SF | PF | AF), ("popcnt", 0)):
        for d, a in regs(2):
            add("%s%s %s, %s" % (m, s, R(a), R(d)), w, u)
        for mem in M:
            for d in FEW:
                add("%s%s %s, %s" % (m, s, mem[0], R(d)), w, u, mem)
    for mem in M:
        for d in FEW:
            add("movbe%s %s, %s" % (s, mem[0], R(d)), w, 0, mem)
            add("movbe%s %s, %s" % (s, R(d), mem[0]), w, 0, mem)
        add("movbe%s %s, %s" % (s, R(SP), mem[0]), w, 0, mem)

with open(os.path.join(OUT, "cases.s"), "w") as f:
    # P##name by the assembler: --defsym cannot rename, so two prefixes are written as text.
    f.write("\t.text\n")
    # Every case is entered by a jump, with a stack pointer of any value: (%rsp) is no return address.
    f.write("@P@enter:\tmovq asm_state+32(%rip), %rsp\n\tjmp *@P@cases(,%rax,8)\n" if BITS == 64 else
            "@P@enter:\tmovl asm_state+16, %esp\n\tjmp *@P@cases(,%eax,4)\n")
    # And left by one way: a case may write to the top of its stack, and a jump to another file right after that
    # looks like a function that ends by jumping to an address of its own.
    f.write("@P@done:\txchg %{0}, @P@spare\n\txchg %{0}, @P@spare\n\tjmp asm_done\n".format("rsp" if BITS == 64 else "esp")
            .replace("spare", "spare(%rip)" if BITS == 64 else "spare"))
    for i, c in enumerate(cases):
        # nop: an instruction with an operand in memory whose own address is in a table stays
        f.write("@P@%d:\tnop\n\t%s\n\tjmp @P@done\n" % (i, c[0]))
    f.write("\t.section .rodata\n\t.p2align 3\n\t.globl @P@cases\n@P@cases:\n")
    for i in range(len(cases)):
        f.write("\t%s @P@%d\n" % (".quad" if BITS == 64 else ".long", i))
    f.write("\t.data\n\t.p2align 3\n@P@spare:\t.quad 0\n")
    f.write("\t.section .note.GNU-stack,\"\",@progbits\n")
with open(os.path.join(OUT, "cases.h"), "w") as f:
    f.write("#define CASES %d\nstatic const struct Case cases[CASES] = {\n" % len(cases))
    for t, w, u, m in cases:
        _, b, i, s, d, how = m or ("", -1, -1, 0, 0, 0)
        f.write('{"%s", %d, 0x%x, %d, %d, %d, %d, %d, %d},\n' % (t, w, u, 1 if m else 0, b, i, s, d, how))
    f.write("};\n")
print(len(cases))
