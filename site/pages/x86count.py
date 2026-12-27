# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Three ways of counting, each in four levels of certainty (imported by compat.py).

functions     what a programmer can call in this language on this processor
instructions  the x86 instructions those functions become
all x86       every instruction in the catalogue of Intel XED (plugins/swarog/matrix/x86/inventory.json),
              counted once by its name there ("iclass"), whatever its operand sizes and encodings

An instruction is as good as the best function that leads to it, and it is sure where the processor
has it. The pages of the instructions (instructions.py) show the very states that are counted here: state(). Which instruction a function becomes was found by compiling one call of the C function; a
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


LONG_MODE = ("LONGMODE", "FXSAVE64")  # what every 64-bit PC has beside the instructions of a Pentium 4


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
        self.has_forms = {}  # processor -> (set, instruction) it has
        for i, rung in enumerate(rows["rungs"]):
            native = {tuple(k.split("/")) for k, row in rows["instructions"].items() if row["s"][i] == "N"}
            if rung == "x86-64":
                # The catalogue has no "any 64-bit PC"; the Pentium 4 stands for it, and the first ones were 32-bit.
                native |= {(s, c) for s in LONG_MODE for c in self.inventory["isa_sets"][s]["iclasses"]}
            self.has_forms[rung] = frozenset(native)
            self.has[rung] = frozenset(c for _, c in native)
        self._forms, self._users = {}, {}

    def forms_of(self, name):
        """(set, instruction) of the catalogue for everything a function becomes; None where nobody knows."""
        if name not in self._forms:
            self._forms[name] = None
            for cat in self.catalogues:
                if name in cat and "instructions" in cat[name]:
                    keys = (fullmatrix.instruction_key(self.inventory, *x) for x in cat[name]["instructions"])
                    self._forms[name] = sorted({k for k in keys if k})
                    break
        return self._forms[name]

    def instructions_of(self, name):
        """The same without the sets."""
        forms = self.forms_of(name)
        return None if forms is None else {c for _, c in forms}

    def users(self, functions, forms=False):
        """instruction (or, with forms, set and instruction) -> the functions that become it."""
        key = id(functions), forms
        if key not in self._users:
            out = collections.defaultdict(list)
            for name in sorted(functions):
                for k in (self.forms_of(name) if forms else self.instructions_of(name)) or ():
                    out[k].append(name)
            self._users[key] = functions, dict(out)  # the functions are kept, so that the id stays theirs
        return self._users[key][1]

    def state(self, functions, i, what):
        """(cell, reason) of an instruction, or of a form (set, instruction), on processor number i: "own" where the processor
        has it, else those of the best function that becomes it; (None, None) where no function does."""
        forms = isinstance(what, tuple)
        if what in (self.has_forms if forms else self.has)[x86map.RUNGS[i][0]]:
            return "own", None
        cells = collections.Counter((functions[n][1][i], functions[n][3][i]) for n in self.users(functions, forms).get(what, ()))
        if not cells:
            return None, None
        # the best level first, then what most functions say, then the alphabet
        rank = lambda x: (LEVELS.index(LEVEL[x[0]]) if x[0] in LEVEL else len(LEVELS), x[0] == "own", -cells[x], x[0], x[1] or "")
        cell, reason = min(cells, key=rank)
        # another instruction of the processor does the work of the function: right, but this instruction is replaced
        return ("ok", None) if cell == "own" else (cell, reason)

    def count(self, functions, i):
        """(functions, instructions, all x86, extra) for processor number i; the first three are Shares."""
        has = self.has[x86map.RUNGS[i][0]]
        cells = collections.Counter(x[1][i] for x in functions.values())
        states = {c: self.state(functions, i, c)[0] for c in self.catalogue}
        whole = {c: LEVEL.get(cell, "missing") for c, cell in states.items()}
        reached = {c for n, x in functions.items() if x[1][i] in LEVEL for c in self.instructions_of(n) or ()}
        return (Share(LEVEL[c] for c in cells.elements() if c in LEVEL), Share(whole[c] for c in reached), Share(whole.values()), {
            "cells": cells, "unmapped": sum(x[1][i] in LEVEL and self.instructions_of(n) is None for n, x in functions.items()), "has": len(has),
            "no_function": sum(states[c] not in LEVEL for c in self.catalogue)})
