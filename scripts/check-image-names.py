#!/usr/bin/env python3
"""Do the names of the guest image files agree in the image builders, the server.env template, the wizard and
docs/install.md? Fails when a name cannot be found. No builder for the kernel is in the repository: its name is
compared between the template, the wizard and the guide only.

    python3 -I scripts/check-image-names.py [repository]
"""
import fnmatch, pathlib, re, sys

ROOT = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parents[1])
TEMPLATE, WIZARD, GUIDE = "deploy/systemd/server.env.example", "deploy/setup.sh", "docs/install.md"
BUILDERS = {"KOVAL_FC_ROOTFS": "plugins/rust/build-rust-image.sh", "KOVAL_FC_ROOTFS_C": "plugins/c/build-c-image.sh"}
WIZARD_VAR = {"KOVAL_FC_KERNEL": "KERNEL", "KOVAL_FC_ROOTFS": "ROOTFS", "KOVAL_FC_ROOTFS_C": "ROOTFS_C"}
BLOCKS = "deploy/blocks"   # build.sh there makes koval-block-<name>-... for every <name>.json
COMMIT = "0123456789ab"   # stands for the 12 characters of a commit in a sample name
problems = []


def read(path):
    try:
        return (ROOT / path).read_text(encoding="utf-8")
    except OSError as e:
        problems.append("%s: cannot read: %s" % (path, e.strerror))
        return ""


def find(path, text, regex, what):
    m = re.search(regex, text, re.M)
    if not m:
        problems.append("%s: no %s found" % (path, what))
    return m.group(1) if m else None


def built(path):
    """A file name as this builder makes it, from its OUT= line."""
    text = read(path)
    name = find(path, text, r"^OUT=\$WORK/(\S+)$", "OUT=$WORK/<name> line")
    find(path, text, r'(mksquashfs - "\$OUT\.squashfs")', 'mksquashfs into "$OUT.squashfs"')
    if name is None:
        return None
    if "$RUST_VERSION" in name:
        version = find(path, text, r"^RUST_VERSION=\$\{RUST_VERSION:-([0-9.]+)\}", "default RUST_VERSION")
        name = name.replace("$RUST_VERSION", version or "?")
    name = name.replace("${COMMIT:0:12}", COMMIT).replace("$C12", COMMIT)
    if "$" in name:
        problems.append("%s: cannot work out the name %s" % (path, name))
    return name + ".squashfs"


template, wizard, guide = read(TEMPLATE), read(WIZARD), read(GUIDE)
samples = {key: built(path) for key, path in BUILDERS.items()}
patterns = {}
for key, var in WIZARD_VAR.items():
    mine = find(TEMPLATE, template, r"^%s=@IMAGES@/(\S+)$" % key, key + "=@IMAGES@/<name> line")
    theirs = find(WIZARD, wizard, r"""\b%s=\$\(newest "\$d" '([^']+)'\)""" % var, var + " pattern")
    if mine is None or theirs is None:
        continue
    patterns[key] = mine
    if mine != theirs:
        problems.append("%s: %s is %s, but %s looks for %s" % (TEMPLATE, key, mine, WIZARD, theirs))
    if "| `%s` |" % mine not in guide:
        problems.append("%s: no table row for `%s`" % (GUIDE, mine))
for key, sample in samples.items():
    for other, pattern in patterns.items():
        if sample and fnmatch.fnmatchcase(sample, pattern) != (other == key):
            problems.append("%s makes %s, which the pattern of %s (%s) %s" % (
                BUILDERS[key], sample, other, pattern, "does not match" if other == key else "matches"))
# every image file the guide names must be one a builder makes (or the pattern for it)
named = {n.replace("<commit12>", COMMIT) for n in re.findall(r"koval-(?:[\w.*-]|<commit12>)*\.squashfs", guide)}
blocks = {n for n in named if n.startswith("koval-block-")}
if blocks:
    find(BLOCKS + "/build.sh", read(BLOCKS + "/build.sh"), r'(f"koval-block-\{name\}-)', "name of a block")
for name in sorted(blocks):
    if not any(name.startswith("koval-block-%s-" % j.stem) for j in (ROOT / BLOCKS).glob("*.json")):
        problems.append("%s: names %s, which no builder makes" % (GUIDE, name))
for name in sorted(named - blocks):
    if name not in patterns.values() and not any(s and fnmatch.fnmatchcase(s, name) for s in samples.values()):
        problems.append("%s: names %s, which no builder makes" % (GUIDE, name.replace(COMMIT, "<commit12>")))
for key, sample in samples.items():
    if sample and sample not in named:
        problems.append("%s: does not show the full name %s" % (GUIDE, sample.replace(COMMIT, "<commit12>")))

for p in problems:
    print(p)
if problems:
    sys.exit("image names: %d problem(s)" % len(problems))
print("image names agree: %s (the kernel has no builder here)" % ", ".join(patterns[k] for k in WIZARD_VAR))
