#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Do the generated tests find the mutations that the hand-written tests find?

  mutation.py --llvm 18 --plugin <so> --sde sde64 --work DIR [--only LABEL-REGEX] -o FILE

A sample of the output-changing mutations of test/run-mutation.sh (hidden options of the pass). For
each, the generated tests of the intrinsics the mutated code serves run without and with the option.
"detected": some intrinsic has a failing (variant, MXCSR mode, case) that it did not have without it. Mutations of the feature rewrite,
of diagnostics, of the rule files and of the constant-time checker change no result of a correct
program and are outside what an output comparison can see: they are not in the sample.
"""
import argparse
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402
import gentest  # noqa: E402
import states as st  # noqa: E402

CMP = r"^_mm(256)?_cmp_(ps|pd|ss|sd)$"
FMA = r"^_mm(256)?_f(n)?m(add|sub|addsub|subadd)_(ps|pd|ss|sd)$"
FMA32 = r"^_mm(256)?_f(n)?m(add|sub)_(ps|ss)$"
P = "-swarog-debug-"
# (label, rung, option, names)
SAMPLE = [
    ("crc zlib polynomial", "core2", P + "crc-poly=0xEDB88320", r"crc32"),
    ("crc one bit", "core2", P + "crc-poly=0x82F63B79", r"crc32"),
    ("pcmpstr aggregation 0", "core2", P + "break-agg=0", r"cmp[ei]str"),
    ("pcmpstr aggregation 1", "core2", P + "break-agg=1", r"cmp[ei]str"),
    ("pcmpstr aggregation 2", "core2", P + "break-agg=2", r"cmp[ei]str"),
    ("pcmpstr aggregation 3", "core2", P + "break-agg=3", r"cmp[ei]str"),
    ("bextr length off by one", "core2", P + "bmi-mutation=1", r"bextr"),
    ("bzhi index >= width", "core2", P + "bmi-mutation=2", r"bzhi"),
    ("pdep bit order", "core2", P + "bmi-mutation=3", r"pdep"),
    ("pdep/pext constant mask shift", "core2", P + "bmi-mutation=4", r"pdep|pext"),
    ("pext result position", "core2", P + "bmi-mutation=5", r"pext"),
    ("aes S-box bit", "core2", P + "crypto-mutation=1", r"^_mm_aes"),
    ("aes ShiftRows direction", "core2", P + "crypto-mutation=2", r"^_mm_aes"),
    ("aes RCON", "core2", P + "crypto-mutation=3", r"aeskeygenassist"),
    ("sha rotate", "core2", P + "crypto-mutation=4", r"^_mm_sha(1|256)"),
    ("pclmul imm halves", "core2", P + "crypto-mutation=5", r"clmulepi64"),
    ("cmp predicate imm[2:0]", "core2", P + "fp-mutation=1", CMP),
    ("cmp feature ignores imm", "core2", P + "fp-mutation=2", CMP),
    ("vcvtps2ph ignores MXCSR.RC", "core2", P + "fp-mutation=3", r"cvtps_ph"),
    ("vcvtps2ph directed rounding", "core2", P + "fp-mutation=4", r"cvtps_ph"),
    ("floor/ceil under FTZ", "core2", P + "fp-mutation=5", r"^_mm(256)?_(floor|ceil)_"),
    ("f32 rounding via cvtps2dq", "core2", P + "fp-mutation=6", r"^_mm(256)?_(floor|ceil|round)_(ps|ss)"),
    ("half to float keeps sNaN", "core2", P + "fp-mutation=7", r"cvtph_ps|cvtsh_ss"),
    ("float to half ignores DAZ", "core2", P + "fp-mutation=8", r"cvtps_ph"),
    ("half to float -0 under RC down", "core2", P + "fp-mutation=9", r"cvtph_ps"),
    ("fma no NaN fix-up", "core2", P + "fma-mutation=1", FMA),
    ("fma NaN priority", "core2", P + "fma-mutation=2", FMA),
    ("fma no fneg look-through", "core2", P + "fma-mutation=3", FMA),
    ("fma default NaN sign", "core2", P + "fma-mutation=4", FMA),
    ("fma round-to-odd fix-up", "core2", P + "fma-mutation=6", FMA32),
    ("fma TwoSum term", "core2", P + "fma-mutation=7", FMA32),
    ("fma odd step", "core2", P + "fma-mutation=8", FMA32),
    ("fma fast path midpoint", "core2", P + "fma-mutation=9", FMA32),
    ("fma fast path denormal", "core2", P + "fma-mutation=10", FMA32),
    ("permd half selector bit", "ivybridge", P + "perm-mutation=1", r"permutevar8x32"),
    ("permd halves swapped", "ivybridge", P + "perm-mutation=2", r"permutevar8x32"),
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    ap.add_argument("--plugin", required=True)
    ap.add_argument("--sde", default=os.environ.get("SDE") or "")
    ap.add_argument("--work", required=True)
    ap.add_argument("--only")
    ap.add_argument("--jobs", type=int, default=common.jobs())
    ap.add_argument("-o", "--output", required=True)
    a = ap.parse_args()
    common.limit()
    a.plugin, a.opt, a.native_rung = os.path.abspath(a.plugin), 2, True
    cat = st.load_catalog(os.path.join(common.MATRIXDIR, "intrinsics-llvm%d.json" % a.llvm))
    tools = st.tools_of(a.llvm_bin, a.llvm)
    import matrix as support
    a.rung_features, control, out = {}, {}, []
    for k, (label, rung, option, pattern) in enumerate(SAMPLE):
        if a.only and not re.search(a.only, label):
            continue
        cpu, bits, _ = st.RUNGS[rung]
        if rung not in a.rung_features:
            a.rung_features[rung] = support.list_cells(tools["opt"], a.plugin, cpu, bits)[0]
        names, _ = gentest.select(cat, None, rung, pattern)
        key = (rung, pattern)
        if key not in control:
            a.options = []
            control[key] = gentest.run_rung(a, tools, cat, rung, names, os.path.join(a.work, "c%d" % k))
        a.options = [option]
        rows = gentest.run_rung(a, tools, cat, rung, names, os.path.join(a.work, "m%d" % k))
        base = control[key]
        compared = ("ok", "oracle-unstable", "mismatch", "mismatch-mxcsr")
        usable = [n for n in names if base[n]["r"] in compared]
        # detected: a failing (variant, MXCSR mode, case) that the control does not have
        found = [n for n in usable if rows[n]["r"] == "crash"
                 or rows[n].get("_failing", set()) - base[n].get("_failing", set())]
        verdict = "detected" if found else "MISSED" if usable else "NO CONTROL"
        row = {"label": label, "rung": rung, "option": option, "verdict": verdict, "intrinsics": len(names),
               "usable": len(usable), "detected_by": len(found), "example": found[:3],
               "not_usable": sorted("%s:%s" % (n, base[n]["r"]) for n in names if n not in usable)[:5]}
        out.append(row)
        print("%-32s %s (%d of %d compared intrinsics) %s" % (
            label, verdict, len(found), len(usable), " ".join(found[:3])), flush=True)
    with open(a.output, "w") as f:
        json.dump(out, f, indent=1)


if __name__ == "__main__":
    main()
