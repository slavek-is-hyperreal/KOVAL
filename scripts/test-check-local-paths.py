#!/usr/bin/env python3
"""Does check-local-paths.sh reject what it must? Every case is a throwaway git repository.

    python3 -I scripts/test-check-local-paths.py [checker]
"""
import os, pathlib, subprocess, sys, tempfile

CHECKER = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).with_name("check-local-paths.sh")).resolve()

# Built from pieces, so this file passes the check it tests.
HOME, USERS = "/ho" "me/", "/Us" "ers/"
PRIVATE, ALLOWED = HOME + "alice/notes", HOME + "developer/notes"
POOL = "/vectorlegis_" "ssd_pool/x"

# title, files (None: not a repository), must pass, text the output must hold
CASES = [
    ("private path alone", {"a.txt": PRIVATE}, False, "a.txt"),
    ("private Users path", {"a.txt": USERS + "alice/x"}, False, "a.txt"),
    ("private after allowed, one line", {"a.txt": f"{ALLOWED} {PRIVATE}"}, False, "a.txt"),
    ("private before allowed, one line", {"a.txt": f"{PRIVATE} {ALLOWED}"}, False, "a.txt"),
    ("file under a folder that looks allowed", {"x" + HOME + "user/a.txt": PRIVATE}, False, "a.txt"),
    ("private path in a binary file", {"a.bin": f"\0\1{PRIVATE}\0"}, False, "a.bin"),
    ("storage path in a binary file", {"a.bin": f"\0\1{POOL}\0"}, False, "a.bin"),
    ("file name with a blank", {"a b.txt": PRIVATE}, False, "a b.txt"),
    ("no tracked files", {}, False, "no files"),
    ("outside a git repository", None, False, "not in a git"),
    ("placeholders only", {"a.txt": f"{ALLOWED} {HOME}user", "b c.bin": "\0" + ALLOWED}, True, "2 files"),
]


def run(files):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    with tempfile.TemporaryDirectory() as top:
        env["GIT_CEILING_DIRECTORIES"] = str(pathlib.Path(top).resolve().parent)
        if files is not None:
            subprocess.run(["git", "init", "-q"], cwd=top, env=env, check=True)
            for name, text in files.items():
                path = pathlib.Path(top, name)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(text.encode())
            subprocess.run(["git", "add", "-A"], cwd=top, env=env, check=True)
        return subprocess.run(["bash", str(CHECKER)], cwd=top, env=env, capture_output=True, text=True, errors="replace")


failed = 0
for title, files, must_pass, needle in CASES:
    done = run(files)
    out = done.stdout + done.stderr
    ok = (done.returncode == 0) == must_pass and needle in out
    failed += not ok
    print(f"{'ok  ' if ok else 'FAIL'} {title}" + ("" if ok else f" (exit {done.returncode}: {out.strip()!r})"))
print(f"{len(CASES) - failed} of {len(CASES)} cases passed")
sys.exit(1 if failed else 0)
