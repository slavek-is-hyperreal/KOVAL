#!/usr/bin/env python3
"""KOVAL's own Cargo.lock: does KOVAL Guard find what cargo-deny finds?
  scripts/guard-own-lock.py <koval-server> <directory of the advisories> <output of cargo deny>
The last file is what `cargo deny --format json check advisories` wrote (to standard error).
Exit 1: cargo-deny names an advisory that Guard does not. What only Guard names is listed (it also reads GitHub's
entries); 2: one of them did not work."""
import json, os, subprocess, sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def of_deny(text):
    """The advisories in cargo-deny's lines, and whether it finished."""
    found, finished = {}, False
    for line in text.splitlines():
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        fields = entry.get("fields") or {}
        advisory = fields.get("advisory")
        if entry.get("type") == "diagnostic" and advisory:
            found[advisory["id"]] = advisory.get("package", "?")
        finished |= entry.get("type") == "summary"
    return found, finished


def compare(deny, guard):
    """(missed by Guard, only in Guard); `guard` is the report."""
    names = {n for f in guard["findings"] for n in [f["id"], *f["aliases"]]}
    only = [f for f in guard["findings"] if not {f["id"], *f["aliases"]} & set(deny)]
    return {i: p for i, p in deny.items() if i not in names}, only


def main():
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    server, data, output = sys.argv[1:]
    run = subprocess.run([server, "advisories-check", os.path.join(REPO, "Cargo.lock"), data], capture_output=True, text=True, timeout=300)
    if run.returncode not in (0, 5):
        print("Guard could not compare the lock file:\n" + run.stdout[-3000:] + run.stderr[-3000:], file=sys.stderr)
        return 2
    guard = json.loads(run.stdout)
    with open(output, encoding="utf-8") as f:
        deny, finished = of_deny(f.read())
    if not finished:
        print("cargo-deny left no summary: it did not finish", file=sys.stderr)
        return 2
    if guard["findings_count"] > len(guard["findings"]):
        print("Guard's list is cut; nothing can be compared", file=sys.stderr)
        return 2
    missed, only = compare(deny, guard)
    print("Guard: %d parts compared, %d findings, data of %s. cargo-deny: %d." % (guard["compared"], guard["findings_count"], guard["database"]["fetched_at"], len(deny)))
    for f in only:
        print("only Guard: %s %s %s (%s)" % (f["component"], f["version"], f["id"], f["kind"]))
    for i, package in missed.items():
        print("MISSED by Guard: %s %s" % (package, i), file=sys.stderr)
    return 1 if missed else 0


if __name__ == "__main__":
    sys.exit(main())
