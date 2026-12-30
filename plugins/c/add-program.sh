#!/bin/bash
# Adds the program that KOVAL starts in a plugin's machine (/koval/plugin, /koval/build.sh) to an image of
# build-c-image.sh. The image is changed: give a copy. No network, no root.
# Usage: add-program.sh IMAGE
set -euo pipefail
export LC_ALL=C
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "add-program.sh: $*" >&2; exit 2; }
IMAGE=${1:-}
[ -f "$IMAGE" ] || die "usage: add-program.sh IMAGE"
IMAGE=$(realpath -e "$IMAGE")
for t in mksquashfs unsquashfs python3; do command -v "$t" >/dev/null || die "$t is needed"; done
# mksquashfs would add it as koval_1.
root=$(unsquashfs -l -d '' "$IMAGE" -max-depth 1) || die "$IMAGE cannot be read"
! grep -qx '/koval' <<< "$root" || die "$IMAGE has a /koval already"
WORK=$(mktemp -d)
trap 'rm -r -- "$WORK"' EXIT
mkdir -p "$WORK/koval"
install -m 755 "$HERE/plugin" "$WORK/koval/plugin"
install -m 755 "$HERE/guest-build-c.sh" "$WORK/koval/build.sh"
# One time for all that is added, so that the same input gives the same bytes.
CREATED=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["created"])' "$HERE/manifest.json")
SOURCE_DATE_EPOCH=$(date -u -d "$CREATED" +%s)
export SOURCE_DATE_EPOCH
find "$WORK" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
# mksquashfs adds to an image that exists.
mksquashfs "$WORK" "$IMAGE" -all-root -no-xattrs -no-progress -no-recovery -processors 2 >/dev/null
unsquashfs -cat "$IMAGE" koval/plugin | cmp - "$HERE/plugin" || die "the program is not in the image"
unsquashfs -cat "$IMAGE" koval/build.sh | cmp - "$HERE/guest-build-c.sh" || die "the build script is not in the image"
