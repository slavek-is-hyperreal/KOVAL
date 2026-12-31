#!/bin/bash
# The root image of the scanner plugin: a few Debian packages and what they need, taken out of a finished image of
# plugins/c or plugins/rust, so without network and without root. No compiler comes along.
# Usage: make-image.sh BASE-IMAGE NEW-IMAGE
set -euo pipefail
umask 022
export LC_ALL=C
die() { echo "make-image.sh: $*" >&2; exit 2; }
BASE=${1:-} OUT=${2:-}
[ -f "$BASE" ] && [ -n "$OUT" ] && [ ! -e "$OUT" ] || die "usage: make-image.sh BASE-IMAGE NEW-IMAGE (which must not exist)"
for t in mksquashfs unsquashfs python3; do command -v "$t" >/dev/null || die "$t is needed"; done
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
WORK=$(mktemp -d)
trap 'chmod -R u+rwX "$WORK"; rm -r -- "$WORK"' EXIT

unsquashfs -no-progress -no-xattrs -d "$WORK/base" "$BASE" var/lib/dpkg > /dev/null
unsquashfs -lln -d '' "$BASE" > "$WORK/list"
# What the guest's first program (core/sandbox/guest-init.sh) calls, with the packages these need.
python3 -I - "$WORK" bash coreutils dash mount tar <<'PY'
import os, re, sys
work, roots = sys.argv[1], sys.argv[2:]
dpkg = os.path.join(work, "base/var/lib/dpkg")
packages = {}
for text in open(os.path.join(dpkg, "status"), encoding="utf-8").read().split("\n\n"):
    fields = dict(m.groups() for m in re.finditer(r"^([A-Za-z-]+): *(.*)$", text, re.M))
    if fields.get("Status", "").endswith(" installed"):
        packages[fields["Package"]] = (fields, text)
chosen, todo = set(), list(roots)
while todo:
    name = todo.pop()
    if name in chosen:
        continue
    if name not in packages:
        sys.exit(f"make-image.sh: the image has no package {name}")
    chosen.add(name)
    fields = packages[name][0]
    for wanted in ", ".join(filter(None, (fields.get("Pre-Depends"), fields.get("Depends")))).split(","):
        # The first of "a | b" that is there; a virtual package is nobody's file.
        some = [re.split(r"[ :(]", one.strip())[0] for one in wanted.split("|")]
        todo += [one for one in some if one in packages][:1]
kind = {}
for line in open(os.path.join(work, "list"), encoding="utf-8", errors="surrogateescape"):
    parts = line.rstrip("\n").split(None, 5)
    if len(parts) == 6 and parts[5].startswith("/"):
        kind[parts[5].split(" -> ")[0] if parts[0][0] == "l" else parts[5]] = parts[0][0]
files, folders, info = set(), {"/var/lib/dpkg/info", "/etc/koval"}, []
for name in sorted(chosen):
    own = [n for n in (f"{name}.list", f"{name}:amd64.list") if os.path.exists(os.path.join(dpkg, "info", n))]
    if len(own) != 1:
        sys.exit(f"make-image.sh: no list of the files of {name}")
    info += [own[0], own[0][:-4] + "md5sums"]
    for path in open(os.path.join(dpkg, "info", own[0]), encoding="utf-8").read().splitlines():
        # Some lists name /lib/..., which is a link to /usr/lib.
        real = path if path in kind else "/usr" + path
        (folders if kind.get(real) == "d" else files).add(real) if real in kind else None
root = os.path.join(work, "root")
for f in sorted(folders):
    os.makedirs(root + f, exist_ok=True)
open(os.path.join(work, "files"), "w", encoding="utf-8").write("".join(f[1:] + "\n" for f in sorted(files)))
with open(root + "/var/lib/dpkg/status", "w", encoding="utf-8") as f:
    f.write("".join(packages[n][1].strip("\n") + "\n\n" for n in sorted(chosen)))
for name in info:
    if os.path.exists(os.path.join(dpkg, "info", name)):
        os.replace(os.path.join(dpkg, "info", name), root + "/var/lib/dpkg/info/" + name)
with open(root + "/etc/koval/packages.txt", "w", encoding="utf-8") as f:
    f.writelines(f"{n}\t{packages[n][0]['Version']}\n" for n in sorted(chosen))
print("packages:", " ".join(sorted(chosen)))
PY
unsquashfs -no-progress -no-xattrs -no-wildcards -f -d "$WORK/root" -ef "$WORK/files" "$BASE" > /dev/null
# Nobody here needs another user's rights; one time for all files, so that the same input gives the same bytes.
find "$WORK/root" -type f -perm /6000 -exec chmod ug-s {} +
CREATED=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["created"])' "$HERE/manifest.json")
SOURCE_DATE_EPOCH=$(date -u -d "$CREATED" +%s)
export SOURCE_DATE_EPOCH
find "$WORK/root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
chmod 755 "$WORK/root"
mksquashfs "$WORK/root" "$OUT" -comp zstd -Xcompression-level 15 -processors 2 -all-root -no-xattrs -no-progress -noappend > /dev/null
echo "built $OUT ($(stat -c %s "$OUT") bytes)"
