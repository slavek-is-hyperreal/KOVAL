#!/usr/bin/env python3
"""Does promote.yml move main only when it must? Runs the script of its `check` step with a stand-in `gh`,
and checks that its two lists of required workflows agree with the workflow files. Needs bash and jq.

    python3 -I scripts/test-promote.py
"""
import json, os, pathlib, re, subprocess, sys, tempfile

FLOWS = pathlib.Path(__file__).resolve().parent.parent / ".github" / "workflows"
# Named here on purpose: a workflow that leaves promote.yml must leave this list too.
REQUIRED = ["docs", "rust", "supply-chain", "swarog", "swarog-sde", "doctor-action", "cacheparams"]


def block(text, key):
    """The lines indented below the first line that is `key`."""
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.strip() == key:
            deep = len(line) - len(line.lstrip())
            body = []
            for below in lines[i + 1:]:
                if below.strip() and len(below) - len(below.lstrip()) <= deep:
                    break
                body.append(below)
            return body
    return []


def script(promote):
    step = promote[promote.index("id: check"):]
    body = block(step, "run: |")
    assert any("gh api" in line for line in body), "the script of the check step was not found"
    cut = min(len(x) - len(x.lstrip()) for x in body if x.strip())
    return "\n".join(x[cut:] for x in body)


def run(code, runs):
    """What the step writes to GITHUB_OUTPUT when the API answers with these runs."""
    with tempfile.TemporaryDirectory() as top:
        top = pathlib.Path(top)
        (top / "answer.json").write_text(json.dumps({"workflow_runs": runs}))
        (top / "gh").write_text('#!/bin/sh\ncat "$ANSWER"\n')
        (top / "gh").chmod(0o755)
        env = dict(os.environ, PATH=f"{top}:{os.environ['PATH']}", ANSWER=str(top / "answer.json"),
                   GITHUB_OUTPUT=str(top / "out"), SHA="0" * 40, REPO="o/r", GH_TOKEN="x")
        done = subprocess.run(["bash", "-c", code], env=env, capture_output=True, text=True)
        assert done.returncode == 0, f"the step failed: {done.stderr}"
        return (top / "out").read_text().strip()


def one(name, conclusion="success", number=1, attempt=1):
    return {"name": name, "conclusion": conclusion, "run_number": number, "run_attempt": attempt}


def green(but=None):
    return [one(n) for n in REQUIRED if n != but]


def cases():
    yield "all green", green(), True
    yield "cacheparams red", green("cacheparams") + [one("cacheparams", "failure")], False
    yield "cacheparams did not run", green("cacheparams"), False
    yield "no runs at all", [], False
    # The same commit pushed to test a second time: two runs of one workflow. Any order of the answer.
    twice = [
        ("older green, newer red", one("rust", number=7), one("rust", "failure", number=8), False),
        ("older green, newer still running", one("rust", number=7), one("rust", None, number=8), False),
        ("older green after a re-run, newer red", one("rust", number=7, attempt=2),
         one("rust", "failure", number=8), False),
        ("older red, newer green", one("rust", "failure", number=7), one("rust", number=8), True),
    ]
    for title, old, new, ready in twice:
        yield f"{title} (newest first)", green("rust") + [new, old], ready
        yield f"{title} (oldest first)", green("rust") + [old, new], ready


def main():
    promote = (FLOWS / "promote.yml").read_text()
    bad = []
    for title, runs, ready in cases():
        got, want = run(script(promote), runs), f"ready={'true' if ready else 'false'}"
        print("ok  " if got == want else "FAIL", title, "" if got == want else f"(expected {want}, got {got})")
        bad += [] if got == want else [title]

    triggers = [x.strip() for x in re.search(r"^    workflows: \[(.*)\]$", promote, re.M)[1].split(",")]
    listed = re.search(r'required="(.*)"', promote)[1].split()
    files = {re.search(r"^name: (.+)$", t, re.M)[1]: t for t in (p.read_text() for p in FLOWS.glob("*.yml"))}
    for what, ok in [
        ("promote is triggered by exactly the required workflows", sorted(triggers) == sorted(listed)),
        ("the required list is the one this test names", sorted(listed) == sorted(REQUIRED)),
    ]:
        print("ok  " if ok else "FAIL", what)
        bad += [] if ok else [what]
    # A required workflow that does not run for a push to test would block main for ever.
    for name in REQUIRED:
        push = "\n".join(x for x in block(files.get(name, ""), "push:") if not x.lstrip().startswith("#"))
        ok = bool(re.search(r"branches: \[.*\btest\b.*\]", push)) and "paths" not in push
        what = f"{name} runs on every push to test"
        print("ok  " if ok else "FAIL", what)
        bad += [] if ok else [what]
    fixed = [re.findall(r'^  RUSTUP_TOOLCHAIN: "(.+)"$', (FLOWS / f).read_text(), re.M)
             for f in ("rust.yml", "cacheparams.yml")]
    ok = len(fixed[0]) == 1 and fixed[0] == fixed[1]
    what = "cacheparams.yml and rust.yml use one fixed Rust version"
    print("ok  " if ok else "FAIL", what)
    bad += [] if ok else [what]
    sys.exit(f"{len(bad)} failed" if bad else 0)


if __name__ == "__main__":
    main()
