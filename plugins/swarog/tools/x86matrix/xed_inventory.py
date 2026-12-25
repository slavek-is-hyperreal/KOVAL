#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Instruction inventory from the data files of Intel XED (Apache-2.0).

  xed_inventory.py --xed <checkout> -o plugins/swarog/matrix/x86/inventory.json

Only derived facts are written (instruction class names, ISA set names, extension and category
names, CPUID bit names, which XED chip has which ISA set). XED itself is not copied. The checkout
must be clean and at the commit PINNED below. Python standard library only.

The data files are read the way XED's own build reads them: the files named by every files*.cfg
(dec-instructions, enc-instructions, chip-models), the newest VERSION of a record per ICLASS,
UDELETE by UNAME, and a missing ISA_SET defaulting to EXTENSION. Chip lines are expanded with
ALL_OF, COMMON_SUBSET and NOT as pysrc/chipmodel.py does it.
"""
import argparse
import glob
import json
import os
import re
import subprocess
import sys

PINNED_TAG = "v2026.11.29"
PINNED_COMMIT = "65b44abb914477fa25fbe78f0dcc6abd4d6586f1"
REPO = "https://github.com/intelxed/xed"


def clean(path):
    """Lines without comments and blank lines, continuation lines joined (in that order, as XED does)."""
    out, pending = [], ""
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if not line:
                continue
            if line.endswith("\\"):
                pending += line[:-1] + " "
                continue
            out.append(pending + line)
            pending = ""
    return out


def config(datadir):
    """(instruction files, chip files) named by the files*.cfg of the data directory."""
    inst, chips = set(), set()
    cfgs = glob.glob(os.path.join(datadir, "**", "files*.cfg"), recursive=True)
    for cfg in sorted(cfgs):
        base = os.path.dirname(cfg)
        for line in clean(cfg):
            key, _, value = line.partition(":")
            key, value = key.strip(), value.strip()
            if key in ("dec-instructions", "enc-instructions"):
                inst.add(os.path.normpath(os.path.join(base, value)))
            elif key == "chip-models":
                chips.add(os.path.normpath(os.path.join(base, value)))
    missing = [p for p in inst | chips if not os.path.isfile(p)]
    if missing:
        sys.exit("files named by a cfg are missing: %s" % missing[:5])
    return sorted(inst), sorted(chips)


KEYS = ("ICLASS", "UNAME", "VERSION", "EXTENSION", "ISA_SET", "CATEGORY", "CPL")


def records(files):
    recs, udeleted = [], set()
    for path in files:
        cur = None
        for line in clean(path):
            if line.startswith("{"):
                cur = {"file": path}
                continue
            if line.startswith("}"):
                if cur is None or "ICLASS" not in cur or "EXTENSION" not in cur:
                    sys.exit("bad record in %s" % path)
                recs.append(cur)
                cur = None
                continue
            key, sep, value = line.partition(":")
            key, value = key.strip(), value.strip()
            if not sep:
                continue
            if key == "UDELETE":
                udeleted.add(value)
            elif cur is not None:
                if key in KEYS:
                    cur[key] = value
                elif key in ("ATTRIBUTES", "OPERANDS"):
                    cur.setdefault(key, []).append(value)
    newest = {}
    for r in recs:
        v = int(r.get("VERSION", 0))
        newest[r["ICLASS"]] = max(v, newest.get(r["ICLASS"], v))
    kept = [r for r in recs
            if int(r.get("VERSION", 0)) == newest[r["ICLASS"]] and r.get("UNAME") not in udeleted]
    for r in kept:
        r.setdefault("ISA_SET", r["EXTENSION"])
        r["ISA_SET"] = r["ISA_SET"].upper()
    return kept


def chip_table(files):
    d, order = {}, []
    for path in files:
        for line in clean(path):
            name, sep, rest = line.partition(":")
            name = name.strip()
            if not sep or name in d:
                sys.exit("bad or duplicate chip line in %s: %s" % (path, line))
            d[name] = rest.split()
            order.append(name)
    done = {}

    def expand(name, seen=()):
        if name in done:
            return done[name]
        if name in seen or name not in d:
            sys.exit("chip reference loop or unknown chip %s" % name)
        inherited, drop, own = set(), set(), []
        for tok in d[name]:
            m = re.fullmatch(r"(ALL_OF|NOT|COMMON_SUBSET)\(([\w,]+)\)", tok)
            if not m:
                own.append(tok.upper())
            elif m.group(1) == "ALL_OF":
                inherited |= expand(m.group(2), seen + (name,))
            elif m.group(1) == "COMMON_SUBSET":
                a, b = m.group(2).split(",")
                inherited |= expand(a, seen + (name,)) & expand(b, seen + (name,))
            else:
                drop.add(m.group(2).upper())
        done[name] = (inherited - drop) | set(own)
        return done[name]

    for n in order:
        expand(n)
    return order, done


def cpuid_bits(datadir):
    """{ISA_SET: 'bit.leaf... bit...'} from the *cpuid*.xed.txt files."""
    out = {}
    for path in sorted(glob.glob(os.path.join(datadir, "**", "cpuid*.xed.txt"), recursive=True)):
        for line in clean(path):
            name, sep, rest = line.partition(":")
            if sep and name.strip().startswith("XED_ISA_SET_"):
                out[name.strip()[len("XED_ISA_SET_"):]] = " ".join(rest.split())
    return out


# Intel chips, oldest first, used to say in which generation an ISA set first appears.
INTEL_LINE = ("I86 I186 I286 I386 I486 PENTIUM PENTIUMMMX PENTIUMPRO PENTIUM2 PENTIUM3 PENTIUM4 "
              "P4PRESCOTT MEROM PENRYN NEHALEM WESTMERE SANDYBRIDGE IVYBRIDGE HASWELL BROADWELL "
              "SKYLAKE SKYLAKE_SERVER CASCADE_LAKE COOPER_LAKE ICE_LAKE ICE_LAKE_SERVER TIGER_LAKE "
              "ALDER_LAKE SAPPHIRE_RAPIDS EMERALD_RAPIDS GRANITE_RAPIDS DIAMOND_RAPIDS").split()
ATOM_LINE = "BONNELL SALTWELL SILVERMONT AIRMONT GOLDMONT GOLDMONT_PLUS TREMONT SNOW_RIDGE".split()


def build(xed):
    head = subprocess.run(["git", "-C", xed, "rev-parse", "HEAD"], capture_output=True, text=True,
                          check=True).stdout.strip()
    dirty = subprocess.run(["git", "-C", xed, "status", "--porcelain"], capture_output=True, text=True,
                           check=True).stdout.strip()
    if head != PINNED_COMMIT or dirty:
        sys.exit("the XED checkout must be clean and at %s (%s); it is at %s%s"
                 % (PINNED_TAG, PINNED_COMMIT, head, " with changes" if dirty else ""))
    datadir = os.path.join(xed, "datafiles")
    inst_files, chip_files = config(datadir)
    recs = records(inst_files)
    order, chips = chip_table(chip_files)
    bits = cpuid_bits(datadir)
    sets = {}
    for r in recs:
        s = sets.setdefault(r["ISA_SET"], {"extension": set(), "category": set(), "iclasses": set(),
                                           "amd_files": set(), "by_iclass": {}})
        s["extension"].add(r["EXTENSION"])
        s["category"].add(r.get("CATEGORY", "?"))
        s["by_iclass"].setdefault(r["ICLASS"], set()).add(r.get("CATEGORY", "?"))
        s["iclasses"].add(r["ICLASS"])
        s["amd_files"].add(os.sep + "amd" + os.sep in r["file"])
    out_sets = {}
    for name in sorted(sets):
        s = sets[name]
        first = next((c for c in INTEL_LINE if name in chips.get(c, ())), None)
        atom = next((c for c in ATOM_LINE if name in chips.get(c, ())), None)
        out_sets[name] = {
            "extension": sorted(s["extension"]), "category": sorted(s["category"]),
            "cpuid": bits.get(name, ""),
            "first_intel_core": first, "first_intel_atom": atom,
            "chips": [c for c in order if name in chips[c]],
            "amd_only": s["amd_files"] == {True},
            "iclasses": sorted(s["iclasses"]),
        }
        if len(s["category"]) > 1:
            # the set mixes categories: each instruction class keeps its own
            out_sets[name]["iclass_category"] = {c: sorted(v) for c, v in sorted(s["by_iclass"].items())}
    return {
        "format": "swarog-x86-inventory", "version": 0,
        "source": {"repo": REPO, "tag": PINNED_TAG, "commit": PINNED_COMMIT, "licence": "Apache-2.0"},
        "chips": order,
        "isa_sets": out_sets,
    }


def dump(inv):
    """One line per ISA set, so that an update of XED gives a readable diff."""
    out = ["{"]
    for k in ("format", "version", "source", "chips"):
        out.append(" %s: %s," % (json.dumps(k), json.dumps(inv[k])))
    out.append(' "isa_sets": {')
    out.append(",\n".join("  %s: %s" % (json.dumps(k), json.dumps(v)) for k, v in inv["isa_sets"].items()))
    out.append(" }\n}")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--xed", required=True)
    ap.add_argument("-o", "--output", required=True)
    a = ap.parse_args()
    inv = build(a.xed)
    with open(a.output, "w", encoding="utf-8") as f:
        f.write(dump(inv))
    s = inv["isa_sets"].values()
    print("isa sets %d, instruction classes %d, chips %d, amd-only sets %d" % (
        len(inv["isa_sets"]), len(set().union(*(set(v["iclasses"]) for v in s))), len(inv["chips"]),
        sum(v["amd_only"] for v in s)))


if __name__ == "__main__":
    main()
