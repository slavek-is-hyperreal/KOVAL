#!/usr/bin/env python3
"""Does check-image-names.py reject what it must? Each case changes a copy of the files it reads.

    python3 -I scripts/test-check-image-names.py
"""
import pathlib, shutil, subprocess, sys, tempfile

REPO = pathlib.Path(__file__).resolve().parents[1]
CHECKER = REPO / "scripts/check-image-names.py"
TEMPLATE, WIZARD, GUIDE = "deploy/systemd/server.env.example", "deploy/setup.sh", "docs/install.md"
RUST, C = "plugins/rust/build-rust-image.sh", "plugins/c/build-c-image.sh"
BLOCK = "deploy/blocks/build.sh"
FILES = (TEMPLATE, WIZARD, GUIDE, RUST, C, BLOCK, "deploy/blocks/meson.json")

# title, file, old, new (None: remove the file), text the output must hold
CASES = [
    ("template: the old fixed name", TEMPLATE, "koval-c-*.squashfs", "koval-c-trixie.squashfs", "KOVAL_FC_ROOTFS_C is koval-c-trixie"),
    ("template: a key is gone", TEMPLATE, "KOVAL_FC_ROOTFS=", "#KOVAL_FC_ROOTFS=", "no KOVAL_FC_ROOTFS=@IMAGES@"),
    ("template: another kernel name", TEMPLATE, "/vmlinux*", "/vmlinuz*", "KOVAL_FC_KERNEL is vmlinuz*"),
    ("wizard: looks for other names", WIZARD, "'koval-rust-*.squashfs'", "'rust-*.squashfs'", "looks for rust-*.squashfs"),
    ("Rust builder: another name", RUST, "OUT=$WORK/koval-rust-", "OUT=$WORK/rust-", "does not match"),
    ("C builder: a name the Rust pattern takes", C, "OUT=$WORK/koval-c-", "OUT=$WORK/koval-rust-c-",
     "KOVAL_FC_ROOTFS (koval-rust-*.squashfs) matches"),
    ("builder: no OUT= line", C, "\nOUT=$WORK/", "\nNAME=$WORK/", "no OUT=$WORK/<name> line found"),
    ("guide: a name no builder makes", GUIDE, "## By hand", "## By hand\n\nkoval-c-trixie.squashfs",
     "names koval-c-trixie.squashfs, which no builder makes"),
    ("guide: the table has another pattern", GUIDE, "| `vmlinux*` |", "| `vmlinux` |", "no table row for `vmlinux*`"),
    ("guide: a block no builder makes", GUIDE, "## By hand", "## By hand\n\nkoval-block-perl-1-trixie.squashfs",
     "names koval-block-perl-1-trixie.squashfs, which no builder makes"),
    ("block builder: another name", BLOCK, 'f"koval-block-{name}-', 'f"block-{name}-', "no name of a block found"),
    ("guide: missing", GUIDE, None, None, "docs/install.md: cannot read"),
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
for title, path, old, new, expected in CASES:
    code, out = run((path, old, new))
    check(title, code == 1 and expected in out, out)
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
