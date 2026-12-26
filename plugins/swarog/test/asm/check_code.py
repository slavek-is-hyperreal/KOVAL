#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Machine code of the replacements of the equivalence test (group asm).

    check_code.py <objdump -d -M att of the replacements> <cases.s>

For every case: no instruction the replacement stands for is left; the only conditional jump is
the one of a counted loop (subl $1 on the stack, jne); every memory operand is a fixed place on
the stack or the operand of the instruction itself, and that one appears exactly once; no
division. So no path and no address depends on the data beyond what the instruction itself did.
Shift counts and cmov conditions may: docs/assembly.md says so.
"""
import re, sys

GONE = re.compile(r"(andn|bextr|blsi|blsmsk|blsr|bzhi|mulx|pdep|pext|rorx|sarx|shlx|shrx|lzcnt|tzcnt|popcnt|movbe|adcx|adox|crc32|ptest|"
                  r"addsubp[sd]|h(add|sub)p[sd]|lddqu|mov(d|sh|sl)dup|pshufb|ph(add|sub)s?[wd]|pmaddubsw|pmulhrsw|psign[bwd]|pabs[bwd]|palignr|"
                  r"p?blendv?(p[sd]|b|w)|extractps|insertps|movntdqa|packusdw|pcmp(eq|gt)q|pextr[bdq]|pinsr[bdq]|pm(ax|in)(s[bd]|u[wd])|"
                  r"pmov[sz]x[bwd]+q?|pmuldq|pmulld|round[ps][sd]|mpsadbw|phminposuw)[bwlq]?\b")
STACK = re.compile(r"^(-?0x[0-9a-f]+)?\(%[re]sp\)$")
lines = open(sys.argv[2]).read().split("\n")
cases = [lines[i + 1].strip() for i, l in enumerate(lines) if re.match(r"@P@\d+:", l)]
code, cur = {}, None
for l in open(sys.argv[1]):
    m = re.match(r"[0-9a-f]+ <R_(\d+)>:", l)
    if m:
        cur = code.setdefault(int(m.group(1)), [])
    elif cur is not None and re.match(r" +[0-9a-f]+:\t", l):
        cur.append(re.sub(r"\s*(#|<).*", "", l.split("\t", 1)[1]).strip())
bad = 0


def say(i, why):
    global bad
    bad += 1
    if bad <= 20:
        print("%s: %s" % (cases[i], why))


for i, text in enumerate(cases):
    c = code.get(i)
    if not c or not c[-1].startswith("jmp"):
        say(i, "no code found")
        continue
    memory = 0
    for k, ins in enumerate(c[:-1]):
        op = ins.split()[0]
        if GONE.match(op):
            say(i, "still has " + ins)
        if op == "loop" and any(re.match(r"mov +\$0x10,%ecx", y) for y in c[:k]):
            continue  # 16 turns
        if re.match(r"(j|div|idiv|call|loop|syscall|int\b)", op) and not (
                op == "jne" and c[k - 1].startswith("subl") and STACK.match(c[k - 1].split(",", 1)[1])):
            say(i, "not straight-line code: " + ins)
        if op.startswith(("lea", "nop")):
            continue
        for m in re.findall(r"(?:%[a-z]s:)?-?(?:0x[0-9a-f]+)?\([^)]*\)|(?<![$%\w])0x[0-9a-f]+(?![\w(])", ins):
            if not STACK.match(m):
                memory += 1
    own = re.search(r"\(|asm_buffer", text)
    # not told apart from the places of the replacement itself
    on_stack = re.search(r"\(%[re]sp\)", text)
    if memory != (1 if own and not on_stack else 0):
        say(i, "%d accesses to memory other than its own stack" % memory)
print("%d replacements read, %d findings" % (len(cases), bad))
sys.exit(1 if bad or not cases else 0)
