#!/bin/bash
# A language or scanner plugin as one file: takes a finished root image, adds the program that KOVAL starts (add-program.sh) and
# packs it with the manifest, the guides, the translations and the list of tools of the folder PLUGIN. No network and
# no root; the image given is not changed.
#   build.sh PLUGIN --image FILE --sha256 HEX --publisher publisher.json --koval PATH --output DIR [--program FILE]
# --sha256 is the digest the image must have (the script that makes it writes it beside the image). The package is one
# of the publisher in the publisher file, whoever manifest.json names. The result is not signed: `koval plugin sign`.
set -euo pipefail
export LC_ALL=C
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "build.sh: $*" >&2; exit 2; }
[ -f "${1:-}/manifest.json" ] || die "the first argument is the folder of a plugin"
PLUGIN=$(cd "$1" && pwd); shift
IMAGE='' SHA='' PUBLISHER='' KOVAL='' OUTPUT='' PROGRAM=$PLUGIN/plugin
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case "$1" in
        --image) IMAGE=$2 ;; --sha256) SHA=$2 ;; --publisher) PUBLISHER=$2 ;; --koval) KOVAL=$2 ;; --output) OUTPUT=$2 ;; --program) PROGRAM=$2 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift 2
done
[ -f "$IMAGE" ] && [ -n "$SHA" ] && [ -f "$PUBLISHER" ] && [ -x "$KOVAL" ] && [ -d "$OUTPUT" ] ||
    die "--image FILE --sha256 HEX --publisher FILE --koval PROGRAM --output FOLDER are all needed"
for t in unsquashfs sha256sum python3; do command -v "$t" >/dev/null || die "$t is needed"; done
OUTPUT=$(cd "$OUTPUT" && pwd)
WORK=$(mktemp -d "$OUTPUT/.plugin.XXXXXX")
trap 'rm -r -- "$WORK"' EXIT
SRC=$WORK/src
mkdir -p "$SRC/docs" "$SRC/lang" "$SRC/data"

# The digest is that of the copy which is used.
cp -- "$IMAGE" "$SRC/rootfs.squashfs"
chmod 644 "$SRC/rootfs.squashfs"
echo "$SHA  $SRC/rootfs.squashfs" | sha256sum -c --quiet - || die "$IMAGE does not have the digest $SHA"
"$HERE/add-program.sh" "$PLUGIN" "$SRC/rootfs.squashfs" "$PROGRAM"

unsquashfs -cat "$SRC/rootfs.squashfs" etc/koval/packages.txt > "$WORK/packages.txt" || die "$IMAGE has no list of its packages"
unsquashfs -cat "$SRC/rootfs.squashfs" etc/koval/plugin.json > "$WORK/image.json" 2>/dev/null || echo '{}' > "$WORK/image.json"
python3 -I - "$PLUGIN/tools.json" "$WORK/packages.txt" "$WORK/image.json" "$SRC/data/tools.json" <<'PY'
import json, sys
# What each tool is for. "packages" are of the distribution; of "image" the image itself says the version, as the
# tool does: "cargo 1.101.0 (...)".
purpose = json.load(open(sys.argv[1], encoding="utf-8"))
have = dict(line.split("\t")[:2] for line in open(sys.argv[2], encoding="utf-8").read().splitlines() if "\t" in line)
have = {name.split(":")[0]: version for name, version in have.items()}
image = json.load(open(sys.argv[3], encoding="utf-8"))
wanted = {name: (have.get(name), why) for name, why in purpose["packages"].items()}
for name, why in purpose.get("image", {}).items():
    said = str(image.get(name, "")).split()
    wanted[name] = (said[1] if len(said) > 1 and said[0] == name else None, why)
missing = sorted(name for name, (version, _) in wanted.items() if not version)
if missing:
    sys.exit(f"build.sh: the image lacks the tools {missing}")
tools = [{"name": n, "version": wanted[n][0], "purpose": wanted[n][1]} for n in sorted(wanted)]
json.dump(tools, open(sys.argv[4], "w", encoding="utf-8"), indent=1)
PY
# Every package of the image, also those that nobody has a purpose for.
install -m 644 "$WORK/packages.txt" "$SRC/data/packages.txt"
python3 -I - "$PLUGIN/manifest.json" "$PUBLISHER" "$SRC/manifest.json" <<'PY'
import json, sys
manifest, publisher = (json.load(open(p, encoding="utf-8")) for p in sys.argv[1:3])
manifest["publisher"] = publisher["id"]
# The list of the packages is made here, so it is named here.
manifest["files"].append({"path": "data/packages.txt", "role": "data"})
json.dump(manifest, open(sys.argv[3], "w", encoding="utf-8"), indent=2, ensure_ascii=False)
PY
install -m 644 "$PLUGIN"/docs/*.md "$SRC/docs/"
install -m 644 "$PLUGIN"/lang/*.po "$SRC/lang/"
"$KOVAL" plugin pack "$SRC" --publisher "$PUBLISHER" --output "$OUTPUT"
