#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Which C intrinsics Rust's core::arch offers under the same name (names only).

  rust_names.py --stdarch <rust-src>/library/stdarch --release <rustc version> -o matrix/x86/rust-names.json
"""
import argparse
import glob
import json
import os
import re

ap = argparse.ArgumentParser()
ap.add_argument("--stdarch", required=True)
ap.add_argument("--release", required=True)
ap.add_argument("-o", "--output", required=True)
a = ap.parse_args()
names = {}
for mod in ("x86", "x86_64"):
    for p in glob.glob(os.path.join(a.stdarch, "crates", "core_arch", "src", mod, "**", "*.rs"), recursive=True):
        with open(p, encoding="utf-8") as f:
            for m in re.finditer(r"pub (?:const )?(?:unsafe )?(?:const )?fn (_\w+)\s*[<(]", f.read()):
                names.setdefault(m.group(1), mod)
with open(a.output, "w") as f:
    json.dump({"format": "swarog-rust-names", "version": 0, "rustc": a.release, "names": names}, f,
              sort_keys=True, separators=(",", ":"))
    f.write("\n")
print(len(names))
