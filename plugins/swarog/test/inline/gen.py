#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Every form of inline assembly that lib/lower/inline.inc replaces, as C functions.

    gen.py <64|32> <att|intel> <directory>      writes cases.c and cases.h, prints how many

A case is a function `void P(n)(const unsigned char *in, unsigned char *out)`: in is 16 bytes of
the first operand, 16 of the second and 16 of memory; out is the result. cases.c is compiled twice,
by clang alone and with the pass, under two names (inline/run.c compares them). With -DLOOP each case
is a loop over n inputs, for the comparison of the jumps (groups/inline.sh, inline_loops).
"""
import os, sys

BITS, INTEL, OUT = int(sys.argv[1]), sys.argv[2] == "intel", sys.argv[3]
WIDE = [32, 64] if BITS == 64 else [32]
LETTER = {8: "b", 16: "w", 32: "l", 64: "q"}
MOD = {8: "b", 16: "w", 32: "k", 64: "q"}
PTR = {8: "byte", 16: "word", 32: "dword", 64: "qword"}
cases = []


def add(name, body):
    cases.append((name, body))


def text(m, w, ops, suffix=True):
    """ops: destination first; the memory operands of Intel's syntax say their size."""
    if INTEL:
        return m + " " + ", ".join(ops)
    return m + (LETTER[w] if suffix else "") + " " + ", ".join(reversed(ops))


def imm(v):
    return str(v) if INTEL else "$%d" % v


def asm(volatile, t, outs, ins, clobbers):
    return '__asm__%s("%s" : %s : %s%s);' % (" volatile" if volatile else "", t, outs, ins, " : " + clobbers if clobbers else "")


def ends(volatile):
    return '"cc", "memory"' if volatile else '"cc"'


# ---- one source ----
for m, widths in (("lzcnt", [16] + WIDE), ("tzcnt", [16] + WIDE), ("popcnt", [16] + WIDE), ("blsi", WIDE), ("blsr", WIDE), ("blsmsk", WIDE)):
    for w in widths:
        u, r = "U%d" % w, MOD[w]
        for v, sfx in ((0, True), (1, False)):
            add(m, "%s r; %s PUT(r);" % (u, asm(v, text(m, w, ["%0", "%1"], sfx), '"=r"(r)', '"r"(GET(%s, 0))' % u, ends(v))))
        add(m + " mem", "%s r; %s PUT(r);" % (u, asm(0, text(m, w, ["%0", "%1"]), '"=r"(r)', '"m"(*(const %s *)(in + 33))' % u, ends(0))))
        add(m + " rm", "%s r; %s PUT(r);" % (u, asm(0, text(m, w, ["%0", "%1"]), '"=&r"(r)', '"rm"(GET(%s, 0))' % u, ends(0))))
        add(m + " tied", "%s r = GET(%s, 0); %s PUT(r);" % (u, u, asm(1, text(m, w, ["%0", "%0"]), '"+r"(r)', "", ends(1))))
        # an address the text writes itself, and named registers
        t = ["%0", "%s ptr [%%1]" % PTR[w]] if INTEL else ["%0", "(%1)"]
        add(m + " (r)", "%s r; %s PUT(r);" % (u, asm(1, text(m, w, t), '"=r"(r)', '"r"(in + 1)', ends(1))))
        add(m + " =d,c", "%s r; %s PUT(r);" % (u, asm(0, text(m, w, ["%0", "%1"]), '"=d"(r)', '"c"(GET(%s, 0))' % u, ends(0))))
        # wider variables, the register named by its letter; 32 bits clear the upper half
        big = "U64" if BITS == 64 else "U32"
        if w == 32 or w == 64:
            add(m + " %k", "%s r; %s PUT(r);" % (big, asm(0, text(m, w, ["%" + r + "0", "%" + r + "1"]), '"=r"(r)', '"r"(GET(%s, 0))' % big, ends(0))))
# ---- two sources: the one that may be memory is 1 (second in Intel's order) or 2 (last) ----
for m, mem in (("andn", 2), ("bextr", 1), ("bzhi", 1), ("sarx", 1), ("shlx", 1), ("shrx", 1), ("pdep", 2), ("pext", 2)):
    for w in WIDE:
        u, r = "U%d" % w, MOD[w]
        a, b = "GET(%s, 0)" % u, "GET(%s, 16)" % u
        for v, sfx in ((0, True), (1, False)):
            add(m, "%s r; %s PUT(r);" % (u, asm(v, text(m, w, ["%0", "%1", "%2"], sfx), '"=r"(r)', '"r"(%s), "r"(%s)' % (a, b), ends(v))))
        for c in ("m", "rm"):
            x = ['"r"(%s)' % a, '"r"(%s)' % b]
            x[mem - 1] = '"%s"(*(const %s *)(in + 33))' % (c, u) if c == "m" else '"rm"(%s)' % (a, b)[mem - 1]
            add(m + " " + c, "%s r; %s PUT(r);" % (u, asm(0, text(m, w, ["%0", "%1", "%2"]), '"=r"(r)', ", ".join(x), ends(0))))
        add(m + " tied 1", "%s r = %s; %s PUT(r);" % (u, a, asm(1, text(m, w, ["%0", "%0", "%1"]), '"+r"(r)', '"r"(%s)' % b, ends(1))))
        add(m + " tied 2", "%s r = %s; %s PUT(r);" % (u, b, asm(0, text(m, w, ["%0", "%1", "%0"]), '"+r"(r)', '"r"(%s)' % a, ends(0))))
        add(m + " same", "%s r; %s PUT(r);" % (u, asm(0, text(m, w, ["%0", "%1", "%1"]), '"=r"(r)', '"r"(%s)' % a, ends(0))))
        if BITS == 64:
            add(m + " %k", "U64 r; %s PUT(r);" % asm(0, text(m, w, ["%" + r + x for x in "012"]), '"=r"(r)', '"r"(GET(U64, 0)), "r"(GET(U64, 16))', ends(0)))
for w in WIDE:
    u = "U%d" % w
    for i in (0, 1, 13, 31, 32, 33, 63, 64, 255):
        add("rorx %d" % i, "%s r; %s PUT(r);" % (u, asm(0, text("rorx", w, ["%0", "%1", imm(i)]), '"=r"(r)', '"r"(GET(%s, 0))' % u, "")))
        add("rorx %d mem" % i, "%s r; %s PUT(r);" % (u, asm(1, text("rorx", w, ["%0", "%1", "%2"]), '"=r"(r)', '"m"(*(const %s *)(in + 35)), "i"(%d)' % (u, i), "")))
# ---- crc32: the checksum is 32 bits in a register of 32 or 64 ----
for w in [8, 16] + WIDE:
    u, d = "U%d" % w, "U64" if w == 64 else "U32"
    src = '"q"(GET(%s, 16))' % u
    for v in (0, 1):
        add("crc32", "%s r = GET(%s, 0); %s PUT(r);" % (d, d, asm(v, text("crc32", w, ["%0", "%1"]), '"+r"(r)', src, ends(v)))
            )
    add("crc32 =r,0", "%s r; %s PUT(r);" % (d, asm(0, text("crc32", w, ["%0", "%2"]), '"=r"(r)', '"0"(GET(%s, 0)), %s' % (d, src), ends(0))))
    t = ["%0", "%s ptr [%%1]" % PTR[w]] if INTEL else ["%0", "(%1)"]
    add("crc32 (r)", "%s r = GET(%s, 0); %s PUT(r);" % (d, d, asm(1, text("crc32", w, t), '"+r"(r)', '"r"(in + 33)', ends(1))))
    if not INTEL:
        add("crc32 mem", "%s r = GET(%s, 0); %s PUT(r);" % (d, d, asm(0, text("crc32", w, ["%0", "%1"]), '"+r"(r)', '"m"(*(const %s *)(in + 33))' % u, ends(0))))
        add("crc32 rm", "%s r = GET(%s, 0); %s PUT(r);" % (d, d, asm(0, text("crc32", w, ["%0", "%1"]), '"+r"(r)', '"rm"(GET(%s, 16))' % u, ends(0))))
# ---- movbe ----
for w in [16] + WIDE:
    u = "U%d" % w
    t = "%s ptr [%%%d]"
    for v in (0, 1):
        add("movbe load", "%s r; %s PUT(r);" % (u, asm(v, text("movbe", w, ["%0", "%1"]), '"=r"(r)', '"m"(*(const %s *)(in + 33))' % u, ends(v))))
        add("movbe store", asm(v, text("movbe", w, ["%0", "%1"]), '"=m"(*(%s *)(out + 1))' % u, '"r"(GET(%s, 0))' % u, ends(v)))
    add("movbe (r)", "%s r; %s PUT(r);" % (u, asm(1, text("movbe", w, ["%0", t % (PTR[w], 1) if INTEL else "(%1)"]), '"=r"(r)', '"r"(in + 34)', ends(1))))
# ---- xmm registers ----
ONE = """pabsb pabsw pabsd phminposuw pmovsxbw pmovsxbd pmovsxbq pmovsxwd pmovsxwq pmovsxdq
    pmovzxbw pmovzxbd pmovzxbq pmovzxwd pmovzxwq pmovzxdq""".split()
TWO = """pshufb phaddw phaddd phaddsw phsubw phsubd phsubsw pmaddubsw pmulhrsw psignb psignw psignd packusdw pcmpeqq pcmpgtq
    pmaxsb pmaxsd pmaxuw pmaxud pminsb pminsd pminuw pminud pmuldq pmulld""".split()
for m in ONE:
    for t in ("V", "F"):
        add(m, "%s r; %s PUT(r);" % (t, asm(0, text(m, 0, ["%0", "%1"], False), '"=x"(r)', '"x"(GET(%s, 0))' % t, "")))
    add(m + " tied", "V r = GET(V, 0); %s PUT(r);" % asm(1, text(m, 0, ["%0", "%0"], False), '"+x"(r)', "", '"memory"'))
for m in TWO:
    for t in ("V", "F"):
        add(m, "%s r = GET(%s, 0); %s PUT(r);" % (t, t, asm(t == "F", text(m, 0, ["%0", "%1"], False), '"+x"(r)', '"x"(GET(%s, 16))' % t, "")))
    add(m + " =x,0", "V r; %s PUT(r);" % asm(0, text(m, 0, ["%0", "%2"], False), '"=x"(r)', '"0"(GET(V, 0)), "x"(GET(V, 16))', ""))
    add(m + " same", "V r = GET(V, 0); %s PUT(r);" % asm(0, text(m, 0, ["%0", "%0"], False), '"+x"(r)', "", ""))
for m, values in (("palignr", list(range(34)) + [64, 128, 255]), ("pblendw", [0, 1, 2, 4, 8, 16, 32, 64, 128, 0x5a, 0xa5, 255]), ("mpsadbw", list(range(8)) + [8, 0xf8, 255])):
    for i in values:
        add("%s %d" % (m, i), "V r = GET(V, 0); %s PUT(r);" % asm(0, text(m, 0, ["%0", "%1", imm(i)], False), '"+x"(r)', '"x"(GET(V, 16))', ""))
    add(m + " i", "V r = GET(V, 0); %s PUT(r);" % asm(1, text(m, 0, ["%0", "%1", "%2"], False), '"+x"(r)', '"x"(GET(V, 16)), "i"(5)', ""))

with open(os.path.join(OUT, "cases.c"), "w") as f:
    f.write("""typedef unsigned char U8; typedef unsigned short U16; typedef unsigned U32; typedef unsigned long long U64;
typedef long long V __attribute__((vector_size(16))); typedef float F __attribute__((vector_size(16)));
#define GET(T, At) ({ T x_; __builtin_memcpy(&x_, in + At, sizeof x_); x_; })
#define PUT(X) __builtin_memcpy(out, &X, sizeof X)
#define J_(A, B) A##B
#define J(A, B) J_(A, B)
#define P(N) J(PREFIX, N)
#ifdef LOOP
#define CASE(N, ...) void P(N)(const unsigned char *in, unsigned char *out, long n) { for (; n; n--, in += 64, out += 32) __VA_ARGS__ }
#else
#define CASE(N, ...) void P(N)(const unsigned char *in, unsigned char *out) __VA_ARGS__
#endif
""")
    for i, (n, b) in enumerate(cases):
        f.write("CASE(%d, { %s }) // %s\n" % (i, b, n))
with open(os.path.join(OUT, "cases.h"), "w") as f:
    f.write("#define CASES %d\n" % len(cases))
    for p in "NR":
        f.write("".join("void %s_%d(const unsigned char *, unsigned char *);\n" % (p, i) for i in range(len(cases))))
    f.write("static const struct Case { const char *name; void (*n)(const unsigned char *, unsigned char *), (*r)(const unsigned char *, unsigned char *); } cases[] = {\n")
    f.write("".join('{"%s", N_%d, R_%d},\n' % (n, i, i) for i, (n, _) in enumerate(cases)) + "};\n")
print(len(cases))
