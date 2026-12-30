#!/bin/bash
# The plugin "C and C++" as one file: takes a finished image of build-c-image.sh, adds the program that KOVAL
# starts (/koval/plugin, /koval/build.sh) and packs it with the manifest. No network and no root; the image given
# is not changed.
#   build.sh --image FILE --sha256 HEX --publisher publisher.json --koval PATH --output DIR
# --sha256 is the digest the image must have (build-c-image.sh writes it beside the image). The package is one of the
# publisher in the publisher file, whoever manifest.json names. The result is not signed: `koval plugin sign`.
set -euo pipefail
export LC_ALL=C
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "build.sh: $*" >&2; exit 2; }
IMAGE='' SHA='' PUBLISHER='' KOVAL='' OUTPUT=''
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case "$1" in
        --image) IMAGE=$2 ;; --sha256) SHA=$2 ;; --publisher) PUBLISHER=$2 ;; --koval) KOVAL=$2 ;; --output) OUTPUT=$2 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift 2
done
[ -f "$IMAGE" ] && [ -n "$SHA" ] && [ -f "$PUBLISHER" ] && [ -x "$KOVAL" ] && [ -d "$OUTPUT" ] ||
    die "--image FILE --sha256 HEX --publisher FILE --koval PROGRAM --output FOLDER are all needed"
for t in unsquashfs sha256sum python3; do command -v "$t" >/dev/null || die "$t is needed"; done
OUTPUT=$(cd "$OUTPUT" && pwd)
WORK=$(mktemp -d "$OUTPUT/.c-plugin.XXXXXX")
trap 'rm -r -- "$WORK"' EXIT
SRC=$WORK/src
mkdir -p "$SRC/docs" "$SRC/lang" "$SRC/data"

# The digest is that of the copy which is used.
cp -- "$IMAGE" "$SRC/rootfs.squashfs"
chmod 644 "$SRC/rootfs.squashfs"
echo "$SHA  $SRC/rootfs.squashfs" | sha256sum -c --quiet - || die "$IMAGE does not have the digest $SHA"
"$HERE/add-program.sh" "$SRC/rootfs.squashfs"

unsquashfs -cat "$SRC/rootfs.squashfs" etc/koval/packages.txt > "$WORK/packages.txt" || die "$IMAGE has no list of its packages"
python3 -I - "$WORK/packages.txt" "$SRC/data/tools.json" <<'PY'
import json, sys
PURPOSE = {"gcc-14": "C compiler", "g++-14": "C++ compiler", "clang-19": "C and C++ compiler, also for PGO and SWARog",
           "binutils": "assembler and linker", "lld-19": "linker", "cmake": "build system", "make": "build system"}
have = dict(line.split("\t")[:2] for line in open(sys.argv[1], encoding="utf-8").read().splitlines() if "\t" in line)
have = {name.split(":")[0]: version for name, version in have.items()}
missing = sorted(PURPOSE.keys() - have.keys())
if missing:
    sys.exit(f"build.sh: the image lacks the packages {missing}")
tools = [{"name": n, "version": have[n], "purpose": PURPOSE[n]} for n in sorted(PURPOSE)]
json.dump(tools, open(sys.argv[2], "w", encoding="utf-8"), indent=1)
PY
python3 -I - "$HERE/manifest.json" "$PUBLISHER" "$SRC/manifest.json" <<'PY'
import json, sys
manifest, publisher = (json.load(open(p, encoding="utf-8")) for p in sys.argv[1:3])
manifest["publisher"] = publisher["id"]
json.dump(manifest, open(sys.argv[3], "w", encoding="utf-8"), indent=2, ensure_ascii=False)
PY
install -m 644 "$HERE"/docs/*.md "$SRC/docs/"
install -m 644 "$HERE"/lang/*.po "$SRC/lang/"
"$KOVAL" plugin pack "$SRC" --publisher "$PUBLISHER" --output "$OUTPUT"
