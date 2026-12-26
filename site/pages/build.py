#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Runs every generator of the site in the right order (Python and Node, no network).

  python3 -I site/pages/build.py           write
  python3 -I site/pages/build.py --check   write nothing; fail when a page is not what its sources give

The release: write its number into RELEASE in frame.py and run this. To look at that state without changing the site:
  KOVAL_SITE_RELEASE=0.1.0 KOVAL_SITE_OUT=/some/copy/of/site python3 -I site/pages/build.py
(a copy, made before; the brand book and the blog are written only into the site itself)."""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
args = [a for a in sys.argv[1:] if a == "--check"]
python = [sys.executable, "-I"]
steps = [[*python, os.path.join(HERE, name), *args] for name in ("pages.py", "roadmap.py", "compat.py")]
if not os.environ.get("KOVAL_SITE_OUT"):
    steps += [["node", os.path.join(ROOT, "site", "blog", "blog.mjs"), *args], [*python, os.path.join(ROOT, "docs", "brand", "build.py"), *args]]
failed = [os.path.basename(s[-1 - len(args)]) for s in steps if subprocess.run(s).returncode]
if failed:
    sys.exit("failed: " + ", ".join(failed))
