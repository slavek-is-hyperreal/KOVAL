#!/usr/bin/env python3
"""The list of instructions of the plugin package, from the matrices in matrix/x86:

    python3 -I plugins/swarog/list.py > instructions.json

One row for each instruction, processor and LLVM: what SWARog does with it there. Instructions that no function of
that compiler gives have no row.
"""
import json
import sys
from pathlib import Path

CPUS = ("pentium-m-m32", "x86-64", "core2", "ivybridge", "haswell")
NO_INTRINSIC = "no intrinsic"


def rows(llvm):
    matrix = json.loads((Path(__file__).resolve().parent / f"matrix/x86/instructions-llvm{llvm}.json").read_text(encoding="utf-8"))
    at = {name: i for i, name in enumerate(matrix["rungs"])}
    for name, states in matrix["instructions"].items():
        for cpu in CPUS:
            state = matrix["codes"][states["s"][at[cpu]]]
            if state != NO_INTRINSIC:
                yield {"id": name, "cpu": cpu, "llvm": llvm, "state": state}


def main():
    all_rows = [row for llvm in ("19", "23") for row in rows(llvm)]
    print("[\n" + ",\n".join(json.dumps(row, separators=(",", ":")) for row in all_rows) + "\n]")
    if not all_rows:
        sys.exit("list.py: the matrices hold no instruction")


if __name__ == "__main__":
    main()
