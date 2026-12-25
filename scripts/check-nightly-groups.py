#!/usr/bin/env python3
"""Is every SWARog test run at night against Intel SDE, or named here with the reason why not?

    python3 -I scripts/check-nightly-groups.py [--root DIR]

The tests: plugins/swarog/test/groups/*.sh, the groups of run-tests.sh and of plugins/swarog/CMakeLists.txt, and every
other add_test of CMake. The nightly list: the `groups:` of every part of .github/workflows/swarog-sde.yml.
Exit status: 0 fine, 1 findings, 2 cannot check (a list is empty or cannot be read: that is never "fine").
"""
import argparse
import re
import sys
from pathlib import Path

# Tests the nightly does not run. An entry that is not needed any more is a finding.
EXCEPTIONS = {
    "matrix": "needs the results of the equivalence groups of all parts in one directory, made with one plugin",
    "x86": "stage 5 matrix checks and generated intrinsic tests; every push runs them without SDE only",
    "mutation": "a long run of its own; every push runs it without SDE, the checks that need SDE run by hand only",
    "isa-tools": "every push runs it without SDE, which skips its two cases with the real XED",
    "rules": "needs no SDE; every push runs it",
    "helpers-rust": "needs no SDE; every push runs it",
}


class CannotCheck(Exception):
    pass


def read(root, path):
    try:
        return (root / path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as e:
        raise CannotCheck(f"cannot read {path}: {e}")


def words(pattern, text, what):
    m = re.search(pattern, text, re.M)
    found = m.group(1).replace(",", " ").split() if m else []
    if not found:
        raise CannotCheck(f"cannot find {what}")
    return found


def tests_of(root):
    """{name: where it is defined}"""
    cmake = read(root, "plugins/swarog/CMakeLists.txt")
    sources = {
        "plugins/swarog/test/groups": [p.stem for p in (root / "plugins/swarog/test/groups").glob("*.sh") if not p.stem.endswith("-mutation")],
        "run-tests.sh": words(r'^GROUPS_RUN=\$\{GROUPS_RUN:-"([^"]*)"\}', read(root, "plugins/swarog/test/run-tests.sh"),
                              "the default GROUPS_RUN of run-tests.sh"),
        "CMakeLists.txt": words(r"^foreach\(g ([^)]*)\)", cmake, "foreach(g ...) of CMakeLists.txt")
        + re.findall(r"^\s*add_test\(NAME swarog-([A-Za-z0-9_-]+)", cmake, re.M),
    }
    out = {}
    for where, names in sources.items():
        if not names:
            raise CannotCheck(f"nothing to compare: {where} is empty")
        for name in names:
            out.setdefault(name, []).append(where)
    return out


def nightly_of(root):
    text = read(root, ".github/workflows/swarog-sde.yml")
    parts = words(r"^\s+part: \[([^\]]*)\]", text, "the list of parts of swarog-sde.yml")
    listed = dict(re.findall(r"^ +- part: (\S+)\n +groups: ([^\n#]*)", text, re.M))
    out = []
    for part in parts:
        if not listed.get(part, "").split():
            raise CannotCheck(f"part {part} of swarog-sde.yml has no groups")
        out += listed[part].split()
    return parts, out


def main(argv):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--root", default=Path(__file__).resolve().parent.parent)
    root = Path(p.parse_args(argv).root)
    try:
        tests = tests_of(root)
        parts, nightly = nightly_of(root)
    except CannotCheck as e:
        print(f"cannot check: {e}", file=sys.stderr)
        return 2
    findings = []
    for name in sorted(set(tests) - set(nightly) - set(EXCEPTIONS)):
        findings.append(f"{name} ({', '.join(tests[name])}) is not run at night and is no exception")
    for name in sorted(set(nightly) - set(tests)):
        findings.append(f"{name} is in swarog-sde.yml but is no test")
    for name in sorted({n for n in nightly if nightly.count(n) > 1}):
        findings.append(f"{name} is in swarog-sde.yml twice")
    for name in sorted(EXCEPTIONS):
        if name not in tests or name in nightly:
            findings.append(f"the exception {name} is not needed any more")
    for f in findings:
        print(f"FINDING {f}")
    for name, why in sorted(EXCEPTIONS.items()):
        print(f"not run at night: {name}: {why}")
    print(f"compared {len(tests)} tests with {len(nightly)} groups in {len(parts)} parts of the nightly, "
          f"{len(EXCEPTIONS)} exceptions: {len(findings)} finding(s)")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
