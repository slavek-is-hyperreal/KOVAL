#!/bin/bash
# The scanner plugin "Doctor" as one file:
#   build.sh --base FILE --base-sha256 HEX --publisher publisher.json --koval PATH --output DIR [--program FILE]
# --base: a finished image of plugins/c or plugins/rust, out of which make-image.sh takes a few packages. --program: the
# finished program; without it cargo builds it from this folder. Its C library must not be newer than that of the image.
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "build.sh: $*" >&2; exit 2; }
BASE='' SHA='' OUTPUT='' PROGRAM='' REST=()
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case "$1" in
        --base) BASE=$2 ;; --base-sha256) SHA=$2 ;; --program) PROGRAM=$2 ;;
        --output) OUTPUT=$2; REST+=("$1" "$2") ;; --publisher|--koval) REST+=("$1" "$2") ;;
        *) die "unknown argument: $1" ;;
    esac
    shift 2
done
[ -f "$BASE" ] && [ -n "$SHA" ] && [ -d "$OUTPUT" ] || die "--base FILE --base-sha256 HEX --output FOLDER are needed"
echo "$SHA  $BASE" | sha256sum -c --quiet - || die "$BASE does not have the digest $SHA"
WORK=$(mktemp -d "$(cd "$OUTPUT" && pwd)/.doctor.XXXXXX")
trap 'rm -r -- "$WORK"' EXIT
if [ -z "$PROGRAM" ]; then
    (cd "$HERE" && cargo build --locked --release --bin koval-doctor-plugin --target-dir "$WORK/target")
    PROGRAM=$WORK/target/release/koval-doctor-plugin
fi
"$HERE/make-image.sh" "$BASE" "$WORK/image.squashfs"
# Not linked statically: koval plugin check would then find the system calls of the whole C library in the program.
wants=$(readelf -W --version-info "$PROGRAM" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1); wants=${wants#GLIBC_}
has=$(unsquashfs -cat "$WORK/image.squashfs" etc/koval/packages.txt | sed -n 's/^libc6\t\([0-9.]*\).*/\1/p')
[ -n "$wants" ] && [ -n "$has" ] && [ "$(printf '%s\n' "$wants" "$has" | sort -V | tail -1)" = "$has" ] ||
    die "the program needs glibc $wants and the image has $has: build it on an older system and give it with --program"
"$HERE/../../formats/plugin/tools/build.sh" "$HERE" --image "$WORK/image.squashfs" \
    --sha256 "$(sha256sum "$WORK/image.squashfs" | cut -d' ' -f1)" --program "$PROGRAM" "${REST[@]}"
