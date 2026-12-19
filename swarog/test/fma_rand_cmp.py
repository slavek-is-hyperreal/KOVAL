#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# fma_rand_cmp.py <n_per_class> <oracle.raw> <other.raw>...
# Counts the results of fma_rand that differ from the oracle, per class and kernel
# (raw files written by `fma_rand <n> <file>`). Prints one table row per file.
import array
import sys

CLASSES = ["random", "near", "cancel", "tie", "subnormal", "overflow", "addend", "special"]


def load(path):
    a = array.array("I")
    with open(path, "rb") as f:
        a.frombytes(f.read())
    return a


def main():
    n = int(sys.argv[1])
    ref = load(sys.argv[2])
    rec = 9  # 8 packed results + 1 scalar per iteration
    if len(ref) != n * rec * len(CLASSES):
        sys.exit("oracle size does not match n")
    print("%-28s" % "file" + "".join(" %10s" % c for c in CLASSES) + " %10s" % "total")
    for path in sys.argv[3:]:
        got = load(path)
        if len(got) != len(ref):
            print("%-28s size mismatch" % path)
            continue
        row, total = [], 0
        for ci in range(len(CLASSES)):
            lo, hi = ci * n * rec, (ci + 1) * n * rec
            d = sum(1 for x, y in zip(ref[lo:hi], got[lo:hi]) if x != y)
            row.append(d)
            total += d
        print("%-28s" % path.rsplit("/", 1)[-1] + "".join(" %10d" % d for d in row) + " %10d" % total)
    print("triples per class: %d (%d packed + %d scalar)" % (n * rec, n * 8, n))


if __name__ == "__main__":
    main()
