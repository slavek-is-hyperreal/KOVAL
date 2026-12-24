#!/usr/bin/env python3
"""Does check-image-names.py reject what it must? Each case changes a copy of the files it reads.

    python3 -I scripts/test-check-image-names.py
"""
import pathlib, shutil, subprocess, sys, tempfile

REPO = pathlib.Path(__file__).resolve().parents[1]
CHECKER = REPO / "scripts/check-image-names.py"
TEMPLATE, WIZARD, GUIDE = "deploy/systemd/server.env.example", "deploy/setup.sh", "docs/install.md"
RUST, C = "deploy/images/build-rust-image.sh", "deploy/images/build-c-image.sh"
FILES = (TEMPLATE, WIZARD, GUIDE, RUST, C)

# title, file, old, new (None: remove the file)
CASES = [
    ("template: the old fixed name", TEMPLATE, "koval-c-*.squashfs", "koval-c-trixie.squashfs"),
    ("template: a key is gone", TEMPLATE, "KOVAL_FC_ROOTFS=", "#KOVAL_FC_ROOTFS="),
    ("template: another kernel name", TEMPLATE, "/vmlinux*", "/vmlinuz*"),
    ("wizard: looks for other names", WIZARD, "'koval-rust-*.squashfs'", "'rust-*.squashfs'"),
    ("Rust builder: another name", RUST, "OUT=$WORK/koval-rust-", "OUT=$WORK/rust-"),
    ("C builder: a name the Rust pattern takes", C, "OUT=$WORK/koval-c-", "OUT=$WORK/koval-rust-c-"),
    ("builder: no OUT= line", C, "\nOUT=$WORK/", "\nNAME=$WORK/"),
    ("guide: a name no builder makes", GUIDE, "## By hand", "## By hand\n\nkoval-c-trixie.squashfs"),
    ("guide: the table has another pattern", GUIDE, "| `vmlinux*` |", "| `vmlinux` |"),
    ("guide: missing", GUIDE, None, None),
]
failed = 0


def run(change):
    with tempfile.TemporaryDirectory() as top:
        for f in FILES:
            to = pathlib.Path(top, f)
            to.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(REPO / f, to)
        if change:
            path, old, new = change
            to = pathlib.Path(top, path)
            if old is None:
                to.unlink()
            else:
                text = to.read_text(encoding="utf-8")
                if old not in text:
                    return None, "nothing to change: %r is not in %s" % (old, path)
                to.write_text(text.replace(old, new), encoding="utf-8")
        p = subprocess.run([sys.executable, "-I", str(CHECKER), top], capture_output=True, text=True)
        return p.returncode, p.stdout + p.stderr


def check(title, ok, out):
    global failed
    failed += not ok
    print("%-48s %s" % (title, "PASS" if ok else "FAIL\n" + out))


code, out = run(None)
check("the files as they are pass", code == 0, out)
for title, path, old, new in CASES:
    code, out = run((path, old, new))
    check(title, code == 1, out)
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
