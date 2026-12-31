#!/bin/bash
# Adds the program that KOVAL starts in the machine of a language or scanner to a finished root image: PROGRAM, by
# default PLUGIN/plugin, as /koval/plugin and PLUGIN/guest-build-*.sh, when there is one, as /koval/build.sh. The image is changed: give a copy. No network, no root.
# Usage: add-program.sh PLUGIN IMAGE [PROGRAM]      (PLUGIN: a folder such as plugins/c)
set -euo pipefail
export LC_ALL=C
die() { echo "add-program.sh: $*" >&2; exit 2; }
PLUGIN=${1:-} IMAGE=${2:-}
PROGRAM=${3:-$PLUGIN/plugin}
[ -f "$PROGRAM" ] && [ -f "$IMAGE" ] || die "usage: add-program.sh PLUGIN IMAGE [PROGRAM]"
IMAGE=$(realpath -e "$IMAGE")
shopt -s nullglob
SCRIPT=("$PLUGIN"/guest-build-*.sh)
shopt -u nullglob
[ "${#SCRIPT[@]}" -le 1 ] || die "$PLUGIN has more than one guest-build-*.sh"
for t in mksquashfs unsquashfs python3; do command -v "$t" >/dev/null || die "$t is needed"; done
# mksquashfs would add it as koval_1.
root=$(unsquashfs -l -d '' "$IMAGE" -max-depth 1) || die "$IMAGE cannot be read"
! grep -qx '/koval' <<< "$root" || die "$IMAGE has a /koval already"
WORK=$(mktemp -d)
trap 'rm -r -- "$WORK"' EXIT
mkdir -p "$WORK/koval"
install -m 755 "$PROGRAM" "$WORK/koval/plugin"
[ "${#SCRIPT[@]}" = 0 ] || install -m 755 "${SCRIPT[0]}" "$WORK/koval/build.sh"
# One time for all that is added, so that the same input gives the same bytes.
CREATED=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["created"])' "$PLUGIN/manifest.json")
SOURCE_DATE_EPOCH=$(date -u -d "$CREATED" +%s)
export SOURCE_DATE_EPOCH
find "$WORK" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
# mksquashfs adds to an image that exists.
mksquashfs "$WORK" "$IMAGE" -all-root -no-xattrs -no-progress -no-recovery -processors 2 >/dev/null
unsquashfs -cat "$IMAGE" koval/plugin | cmp - "$PROGRAM" || die "the program is not in the image"
[ "${#SCRIPT[@]}" = 0 ] || unsquashfs -cat "$IMAGE" koval/build.sh | cmp - "${SCRIPT[0]}" || die "the build script is not in the image"
