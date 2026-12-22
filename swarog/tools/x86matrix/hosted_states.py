#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""States of the functions that SWARog Runtime replaces, for an ordinary Linux program.

  hosted_states.py --llvm 19 [--llvm-bin DIR] --plugin SO --catalog intrinsics-llvm19.json
                   --work DIR --rungs a,b -o states-hosted-llvm19.json

states.py compiles with -ffreestanding, where the pass rightly refuses a system call (docs/runtime.md).
The functions that become RDRAND, RDSEED, RDTSCP or RDPID are compiled once more here without it,
for x86_64 and i386 Linux. -D__MM_MALLOC_H keeps the C library headers out, so no 32-bit ones are
needed; that does not change the attributes of the code. X86TOOLS names the directory of states.py
when this file is not next to it.
"""
import argparse
import os
import re
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.environ.get("X86TOOLS") or os.path.dirname(os.path.abspath(__file__)))
import common  # noqa: E402
import states  # noqa: E402

RUNTIME = re.compile(r"llvm\.x86\.(rdrand|rdseed|rdtscp|rdpid)\b")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    for x in ("--plugin", "--catalog", "--work", "--rungs"):
        ap.add_argument(x, required=True)
    ap.add_argument("-o", "--output", required=True)
    a = ap.parse_args()
    common.limit()
    common.FRONT[:] = [f for f in common.FRONT if f != "-ffreestanding"] + ["-D__MM_MALLOC_H"]
    cat = states.load_catalog(a.catalog)
    names = sorted(n for n, e in cat.items() if any(RUNTIME.match(x) for x in e["llvm"]))
    wanted = a.rungs.split(",")
    result, _ = states.compute(states.tools_of(a.llvm_bin, a.llvm), os.path.abspath(a.plugin), a.llvm, cat,
                               wanted, a.work, names)
    rows = {n: {"s": "".join(states.CODE[result[n][r][0]] for r in wanted)} for n in names}
    obj = {"format": "swarog-x86-states", "version": 0, "llvm": a.llvm,
           "codes": {v: k for k, v in states.CODE.items()},
           "rungs": [{"name": r, "cpu": states.RUNGS[r][0], "bits": states.RUNGS[r][1]} for r in wanted],
           "reasons": [], "intrinsics": rows}
    with open(a.output, "w", encoding="utf-8") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    for n in names:
        print(n, rows[n]["s"], *[result[n][r][1][:100] for r in wanted if result[n][r][1]][:1])


if __name__ == "__main__":
    main()
