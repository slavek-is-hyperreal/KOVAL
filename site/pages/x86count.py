# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Three ways of counting, each in four levels of certainty (imported by compat.py).

functions     what a programmer can call in this language on this processor
instructions  the x86 instructions those functions become
all x86       every instruction in the catalogue of Intel XED (plugins/swarog/matrix/x86/inventory.json),
              counted once by its name there ("iclass"), whatever its operand sizes and encodings

An instruction is as good as the best function that leads to it, and it is sure where the processor
has it. Which instruction a function becomes was found by compiling one call of the C function; a
Rust function takes that of the C function with the same name. The rule that joins the two names is
the one of the instruction tables (tools/x86matrix/fullmatrix.py).
"""
import collections
import os
import sys

import x86map

sys.path.insert(0, os.path.join(x86map.REPO_DATA, "..", "..", "tools", "x86matrix"))
import fullmatrix  # noqa: E402

LEVELS = ("sure", "almost", "builds", "missing")
LEVEL = {"own": "sure", "ok": "sure", "okc": "sure", "diff": "almost", "far": "builds", "unt": "builds",
         "no": "missing", "never": "missing", "opt": "missing", "bad": "missing"}  # "na" and "unk" are not counted


class Share:
    """How many of each level; percentages are whole numbers that add up to 100 (a part under 1 may read 0)."""

    def __init__(self, levels):
        got = collections.Counter(levels)
        self.n = tuple(got[x] for x in LEVELS)
        self.total = sum(self.n)
        self.works = self.total - self.n[3]
        self.pct = percentages(self.n)
        self.works_pct = 100 - self.pct[3] if self.total else 0


def percentages(n):
    """What works is rounded down, so it is never overstated; its parts are rounded to that sum."""
    total, works = sum(n), sum(n[:3])
    if not works:
        return (0, 0, 0, 100 if total else 0)
    whole = max(1, 100 * works // total)
    exact = [whole * x / works for x in n[:3]]
    out = [int(x) for x in exact]
    for i in sorted(range(3), key=lambda i: out[i] - exact[i])[:whole - sum(out)]:
        out[i] += 1
    return (*out, 100 - whole)


class Counter:
    def __init__(self, data):
        self.inventory = x86map.need(data, "inventory.json")
        self.source = self.inventory["source"]
        self.catalogue = frozenset(c for s in self.inventory["isa_sets"].values() for c in s["iclasses"])
        self.catalogues = [x86map.need(data, "intrinsics-llvm%d.json" % v)["intrinsics"] for v in (19, 23, 18)]
        rows = x86map.need(data, "instructions-llvm19.json")
        self.has = {}  # processor -> instructions it has
        for i, rung in enumerate(rows["rungs"]):
            self.has[rung] = frozenset(k.split("/")[1] for k, row in rows["instructions"].items() if row["s"][i] == "N")

    def instructions_of(self, name):
        """The catalogue names of the instructions a function becomes; None where nobody knows."""
        for cat in self.catalogues:
            if name in cat and "instructions" in cat[name]:
                keys = (fullmatrix.instruction_key(self.inventory, *x) for x in cat[name]["instructions"])
                return {k[1] for k in keys if k}
        return None

    def count(self, functions, i):
        """(functions, instructions, all x86, extra) for processor number i; the first three are Shares."""
        has, best, unmapped, cells = self.has[x86map.RUNGS[i][0]], {}, 0, collections.Counter()
        for name, x in functions.items():
            cell = x[1][i]
            cells[cell] += 1
            if cell not in LEVEL:
                continue
            level = LEVELS.index(LEVEL[cell])
            found = self.instructions_of(name)
            unmapped += found is None
            for c in found or ():
                best[c] = min(best.get(c, 3), 0 if c in has else level)
        by_name = {c: LEVELS[v] for c, v in best.items()}
        whole = {c: "sure" if c in has else by_name.get(c, "missing") for c in self.catalogue}
        return (Share(LEVEL[c] for c in cells.elements() if c in LEVEL), Share(by_name.values()), Share(whole.values()), {
            "cells": cells, "unmapped": unmapped, "has": len(has),
            "no_function": sum(c not in has and c not in best for c in self.catalogue)})
