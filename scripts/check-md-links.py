#!/usr/bin/env python3
"""Check relative links and in-file anchors of tracked Markdown files.

Offline: http(s)/mailto links are ignored. Code fences and inline code are
skipped. Exit status 1 when a relative target does not exist.
"""
import os
import re
import subprocess
import sys

root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
files = subprocess.check_output(["git", "ls-files", "*.md"], cwd=root, text=True).split("\n")
link = re.compile(r"(?<!\!)\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)|!\[[^\]]*\]\(([^)\s]+)\)")
bad = 0
for f in filter(None, files):
    # Blog posts use site URLs; site/blog/blog.mjs checks their links.
    if f.startswith("site/blog/posts/"):
        continue
    path = os.path.join(root, f)
    try:
        text = open(path, encoding="utf-8").read()
    except OSError:
        continue
    text = re.sub(r"^(```|~~~).*?^\1", "", text, flags=re.S | re.M)
    text = re.sub(r"`[^`\n]*`", "", text)
    for m in link.finditer(text):
        target = m.group(1) or m.group(2)
        if re.match(r"^([a-z][a-z0-9+.-]*:|#|//)", target, re.I):
            continue
        rel = target.split("#")[0].split("?")[0]
        if not rel:
            continue
        dest = os.path.normpath(os.path.join(os.path.dirname(path), rel))
        if not dest.startswith(root) or not os.path.exists(dest):
            print(f"{f}: broken link: {target}")
            bad += 1
print(f"checked {len(files)} files, {bad} broken link(s)")
sys.exit(1 if bad else 0)
