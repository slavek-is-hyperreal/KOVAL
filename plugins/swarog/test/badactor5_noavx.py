#!/usr/bin/env python3
"""Finding 5.7: does what @without_avx calls (in LLVM IR text) also forbid AVX?  badactor5_noavx.py FILE.ll"""
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
attrs = dict(re.findall(r"^attributes (#\d+) = \{(.*)\}$", text, re.M))
bodies = {n: (a, b) for n, a, b in re.findall(r"^define [^@]*@([\w.]+)\([^\n]*?(#\d+)[^\n]*\{\n(.*?)^\}", text, re.M | re.S)}
todo, seen = ["without_avx"], set()
while todo:
    f = todo.pop()
    if f in seen or f not in bodies:
        continue
    seen.add(f)
    if "-avx," not in attrs[bodies[f][0]] + "," and '-avx"' not in attrs[bodies[f][0]]:
        sys.exit("%s may use AVX and is called from a function that forbids it" % f)
    todo += re.findall(r"call [^@\n]*@([\w.]+)\(", bodies[f][1])
print("looked at", sorted(seen))
sys.exit(len(seen) < 2)
