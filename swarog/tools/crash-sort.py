#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Sort the compiler crashes of a test run.

  crash-sort.py [--known FILE] [--newer FILE] DIR...
                                         read every *.err, *.log, *.txt and *.out below DIR
  crash-sort.py --self-test

Every LLVM stack dump goes to one group:
  refusal   the pass stopped the build with its own message (LLVM prints a stack dump for that, too)
  negative  a deliberate test, listed in test/known-crashes.txt with the reason
  swarog    our bug: the pass is on the stack, its result is not valid IR, or the backend cannot
            select an instruction that the pass left in the module
  llvm      nothing points at the pass: a candidate for an LLVM bug. Repeat it without the plugin and
            with a newer LLVM, look for undefined or invalid input, and only then think of a report.
Exit status: 1 if there is a crash of group swarog, else 0. Python standard library only.
"""
import argparse
import collections
import fnmatch
import os
import re
import sys

START = re.compile(r"PLEASE submit a bug|^Stack dump:", re.M)
FRAME = re.compile(r"^ *#\d+ 0x[0-9a-f]+ (?:0x[0-9a-f]+ )?(.*)$|^\d+ +(\S+ +0x[0-9a-f]+.*)$", re.M)
# frames that every crash has
NOISE = re.compile(r"PrintStackTrace|RunSignalHandlers|SignalHandler|Process::Exit|report_fatal_error|^\(|"
                   r"^(raise|abort|gsignal|pthread_kill|__\w+|_start|main)\b|llvm_unreachable_internal")
PLUGIN = re.compile(r"-(?:f|load-)pass-plugin[= ]\S*SWARogLower")
SUFFIXES = (".err", ".log", ".txt", ".out")
MAX_BYTES = 4 << 20  # of one file: a runaway log must not fill the memory


def known_list(path):
    known = []
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            parts = [p.strip() for p in line.split("|", 2)]
            if len(parts) != 3 or not all(parts):
                sys.exit("%s:%d: expected <file pattern> | <regex> | <reason>" % (path, n))
            known.append((parts[0], re.compile(parts[1].replace("\\x7c", "|")), parts[2]))
    return known


def dumps(text):
    """(message before the dump, dump) of every crash in a text. The 'PLEASE submit' line and the
    'Stack dump:' after it are one crash."""
    at = []
    for m in START.finditer(text):
        if at and m.group().startswith("Stack") and text.startswith("PLEASE", at[-1]) and text.count("\n", at[-1], m.start()) <= 2:
            continue
        at.append(m.start())
    end = 0
    for i, s in enumerate(at):
        stop = at[i + 1] if i + 1 < len(at) else len(text)
        yield text[max(end, s - 4000):s], text[s:stop]
        end = s


def frames(dump):
    """The frames, with symbols ("#1 0x.. name(args) (file+0x..)") or without ("1  file 0x.. name + 12")."""
    return [a or b for a, b in FRAME.findall(dump)]


def functions(dump):
    out = []
    for frame in frames(dump):
        if not NOISE.search(frame):
            out.append(re.sub(r"\(.*", "", frame.replace("(anonymous namespace)::", "")).strip())
    return [f for f in out if f]


def sort_one(name, message, dump, known):
    """(group, reason) of one crash."""
    for pattern, regex, reason in known:
        if fnmatch.fnmatch(name, pattern) and regex.search(message + dump):
            return "negative", reason
    on_stack = "SWARogLower" in "\n".join(frames(dump))
    # what the program said last; older lines belong to earlier commands of the same log
    last = message[-1500:]
    if re.search(r"swarog: internal error", last):
        return "swarog", "internal error of the pass"
    if (on_stack and re.search(r"swarog: |SWARog", last)) or re.search(r"error in backend: swarog: ", last):
        return "refusal", "message of the pass"
    if on_stack:
        return "swarog", "the pass is on the stack"
    if re.search(r"Broken (module|function) found", last) and PLUGIN.search(dump):
        return "swarog", "invalid IR after the pass"
    if re.search(r"Cannot select", last) and PLUGIN.search(dump):
        return "swarog", "the backend cannot select what the pass left"
    if PLUGIN.search(dump):
        return "llvm", "with the plugin loaded, not in it: repeat without it"
    return "llvm", "no plugin"


def collect(roots, known, since=0):
    groups = collections.defaultdict(list)
    for root in roots:
        for d, subdirs, files in os.walk(root):
            subdirs.sort()
            for n in sorted(files):
                if not n.endswith(SUFFIXES):
                    continue
                path = os.path.join(d, n)
                if os.path.islink(path) or not os.path.isfile(path) or os.stat(path).st_mtime < since:
                    continue
                with open(path, "rb") as f:
                    text = f.read(MAX_BYTES).decode("utf-8", "replace")
                rel = os.path.relpath(path, root)
                for message, dump in dumps(text):
                    group, reason = sort_one(rel, message, dump, known)
                    top = " < ".join(functions(dump)[:4]) or "no symbols"
                    groups[group, reason, top].append(rel)
    return groups


def report(groups):
    count = collections.Counter()
    for (group, _, _), files in groups.items():
        count[group] += len(files)
    print("compiler crashes: %d swarog, %d llvm candidates, %d negative tests, %d refusals"
          % tuple(count[g] for g in ("swarog", "llvm", "negative", "refusal")))
    for group in ("swarog", "llvm"):
        for (g, reason, top), files in sorted(groups.items(), key=lambda x: -len(x[1])):
            if g == group:
                print("  %s x%d (%s): %s\n      %s" % (g, len(files), reason, top[:300], files[0]))
    return 1 if count["swarog"] else 0


def self_test():
    please = "PLEASE submit a bug report to ...\nStack dump:\n0.\tProgram arguments: "
    plug = "clang -fpass-plugin=/x/SWARogLower-llvm18.so -c a.c\n"
    core = " #0 0x00007f llvm::sys::PrintStackTrace(llvm::raw_ostream&, int) (/l/libLLVM.so+0x1)\n"
    isel = core + " #1 0x00007f llvm::SelectionDAGISel::SelectCodeCommon(int) (/l/libLLVM.so+0x2)\n"
    ours = core + " #1 0x00007f (anonymous namespace)::SWARogLowerPass::run(llvm::Module&) SWARogLower.cpp:0:0\n"
    known = [("neg/*.err", re.compile("Cannot select"), "the rule is missing on purpose")]
    cases = [
        ("a.err", "fatal error: error in backend: swarog: cannot lower x\n" + please + plug + ours, ["refusal"]),
        ("a.err", "swarog: internal error: the lowered module is not valid IR\n" + please + plug + ours, ["swarog"]),
        ("a.err", please + plug + ours, ["swarog"]),
        ("a.err", "LLVM ERROR: Cannot select: intrinsic %llvm.x86.y\n" + please + plug + isel, ["swarog"]),
        ("a.err", "LLVM ERROR: Cannot select: intrinsic %llvm.x86.y\n" + please + "llc a.ll\n" + isel, ["llvm"]),
        ("a.err", "LLVM ERROR: Broken module found, compilation aborted!\n" + please + plug + core, ["swarog"]),
        ("a.err", please + plug + isel, ["llvm"]),
        ("neg/a.err", "LLVM ERROR: Cannot select: x\n" + please + plug + isel, ["negative"]),
        ("a.err", "Stack dump:\n0.\tProgram arguments: llc a.ll\n" + isel + please + plug + ours, ["llvm", "swarog"]),
        ("a.err", please + plug + "1  SWARogLower-llvm18.so 0x00007f1 pass + 12\n", ["swarog"]),
        ("a.err", "fatal error: error in backend: swarog: no\n" + please + plug + "1  libLLVM.so 0x00007f1 x + 12\n", ["refusal"]),
        ("a.err", "warning: nothing crashed\n", []),
    ]
    bad = 0
    for i, (name, text, want) in enumerate(cases):
        got = [sort_one(name, m, d, known)[0] for m, d in dumps(text)]
        if got != want:
            bad += 1
            print("self-test %d: %s, expected %s" % (i, got, want))
    print("crash-sort self-test: %d cases, %d wrong" % (len(cases), bad))
    return 1 if bad else 0


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--known", default=os.path.join(here, "..", "test", "known-crashes.txt"))
    ap.add_argument("--newer", help="only files changed after this one")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("dir", nargs="*")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    if not a.dir:
        ap.error("no directory")
    return report(collect(a.dir, known_list(a.known), os.stat(a.newer).st_mtime if a.newer else 0))


if __name__ == "__main__":
    sys.exit(main())
