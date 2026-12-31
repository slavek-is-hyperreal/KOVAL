#!/bin/bash
# The compiler pass "SWARog" as one file, out of a finished C image and a finished Rust image that hold it:
#   build.sh --c-image FILE --c-sha256 HEX --rust-image FILE --rust-sha256 HEX --publisher publisher.json --koval PATH --output DIR
# The images are those of plugins/c/build-c-image.sh and plugins/rust/build-rust-image.sh with SWAROG=1, where SWARog was
# built and tested with exactly the compilers that will load it. Nothing is compiled here, so the plugin does what the
# images do. No network and no root; the images are not changed. The result is not signed: `koval plugin sign`.
#
# pass.squashfs holds a folder for each LLVM: llvm-19/swarog and llvm-19/i686 (the compilers of 32-bit builds),
# llvm-23/swarog. KOVAL puts them in the place of /usr/lib/koval/swarog and /usr/lib/koval/i686/swarog.
set -euo pipefail
umask 022
export LC_ALL=C
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "build.sh: $*" >&2; exit 2; }
C='' CSHA='' RUST='' RSHA='' PUBLISHER='' KOVAL='' OUTPUT=''
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case "$1" in
        --c-image) C=$2 ;; --c-sha256) CSHA=$2 ;; --rust-image) RUST=$2 ;; --rust-sha256) RSHA=$2 ;;
        --publisher) PUBLISHER=$2 ;; --koval) KOVAL=$2 ;; --output) OUTPUT=$2 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift 2
done
[ -f "$C" ] && [ -n "$CSHA" ] && [ -f "$RUST" ] && [ -n "$RSHA" ] && [ -f "$PUBLISHER" ] && [ -x "$KOVAL" ] && [ -d "$OUTPUT" ] ||
    die "--c-image FILE --c-sha256 HEX --rust-image FILE --rust-sha256 HEX --publisher FILE --koval PROGRAM --output FOLDER are all needed"
for t in mksquashfs unsquashfs sha256sum python3; do command -v "$t" >/dev/null || die "$t is needed"; done
echo "$CSHA  $C" | sha256sum -c --quiet - || die "$C does not have the digest $CSHA"
echo "$RSHA  $RUST" | sha256sum -c --quiet - || die "$RUST does not have the digest $RSHA"
OUTPUT=$(cd "$OUTPUT" && pwd)
WORK=$(mktemp -d "$OUTPUT/.swarog.XXXXXX")
trap 'chmod -R u+rwX "$WORK"; rm -r -- "$WORK"' EXIT
SRC=$WORK/src
mkdir -p "$SRC/data" "$SRC/docs" "$SRC/lang" "$WORK/pass/llvm-19" "$WORK/pass/llvm-23"

unsquashfs -no-progress -no-xattrs -d "$WORK/c" "$C" usr/lib/koval/swarog usr/lib/koval/i686/swarog etc/koval > /dev/null
unsquashfs -no-progress -no-xattrs -d "$WORK/rust" "$RUST" usr/lib/koval/swarog etc/koval > /dev/null
for f in c/usr/lib/koval/swarog/SWARogLower-llvm19.so c/usr/lib/koval/swarog/bin/swarog-as c/usr/lib/koval/i686/swarog/cc c/etc/koval/swarog.json \
         rust/usr/lib/koval/swarog/SWARogLower-rustc.so rust/usr/lib/koval/swarog/bin/swarog-rustc rust/etc/koval/swarog.json; do
    [ -f "$WORK/$f" ] || die "the ${f%%/*} image has no /${f#*/}: it holds no SWARog, or an old one"
done
mv "$WORK/c/usr/lib/koval/swarog" "$WORK/pass/llvm-19/swarog"
mv "$WORK/c/usr/lib/koval/i686/swarog" "$WORK/pass/llvm-19/i686"
mv "$WORK/rust/usr/lib/koval/swarog" "$WORK/pass/llvm-23/swarog"

# Who the passes are, and the compiler that each was made for: KOVAL compares it with that of the image it builds in.
python3 -I - "$WORK" "$SRC/data/passes.json" <<'PY'
import hashlib, json, sys
work, out = sys.argv[1:]
def read(path):
    return json.load(open(f"{work}/{path}", encoding="utf-8"))
def sha256(*paths):
    h = hashlib.sha256()
    for p in paths:
        h.update(open(f"{work}/pass/{p}", "rb").read())
    return h.hexdigest()
c, rust = read("c/etc/koval/swarog.json"), read("rust/etc/koval/swarog.json")
# An image that was made before both said their source tree has only its commit.
same = "source_tree" if "source_tree" in c and "source_tree" in rust else "commit"
if c[same] != rust[same]:
    sys.exit(f"build.sh: the images hold SWARog of two sources ({same}): {c[same]} and {rust[same]}")
for said, llvm, plugin, assembler in ((c, "19", "SWARogLower-llvm19.so", ("bin/swarog-as", "bin/swarog-cc")), (rust, "23", "SWARogLower-rustc.so", ("bin/swarog-as", "as/as"))):
    if not said["llvm_version"].startswith(llvm + "."):
        sys.exit(f"build.sh: a pass for LLVM {said['llvm_version']} where one for {llvm} belongs")
    at = f"llvm-{llvm}/swarog/"
    if sha256(at + plugin) != said["plugin_sha256"] or sha256(*(at + a for a in assembler)) != said["assembler_sha256"]:
        sys.exit(f"build.sh: the files of LLVM {llvm} are not those that the image names")
image = read("rust/etc/koval/plugin.json")
json.dump({"19": {"pass": c, "compiler": {"llvm": c["llvm_version"]}},
           "23": {"pass": rust, "compiler": {"rustc": image["rustc"], "rustc_path": image["rustc_path"]}}},
          open(out, "w", encoding="utf-8"), indent=1, sort_keys=True)
PY
python3 -I "$HERE/list.py" > "$SRC/data/instructions.json"
python3 -I - "$HERE/manifest.json" "$PUBLISHER" "$SRC/manifest.json" <<'PY'
import json, sys
manifest, publisher = (json.load(open(p, encoding="utf-8")) for p in sys.argv[1:3])
manifest["publisher"] = publisher["id"]
json.dump(manifest, open(sys.argv[3], "w", encoding="utf-8"), indent=2, ensure_ascii=False)
PY
# One time for all files, so that the same images give the same bytes.
CREATED=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["created"])' "$HERE/manifest.json")
SOURCE_DATE_EPOCH=$(date -u -d "$CREATED" +%s)
export SOURCE_DATE_EPOCH
find "$WORK/pass" -type d -exec chmod 755 {} +
find "$WORK/pass" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
mksquashfs "$WORK/pass" "$SRC/pass.squashfs" -comp zstd -Xcompression-level 15 -processors 2 -all-root -no-xattrs -no-progress -noappend > /dev/null
install -m 644 "$HERE/docs/plugin.en.md" "$SRC/docs/en.md"
install -m 644 "$HERE/docs/plugin.pl.md" "$SRC/docs/pl.md"
install -m 644 "$HERE"/lang/*.po "$SRC/lang/"
"$KOVAL" plugin pack "$SRC" --publisher "$PUBLISHER" --output "$OUTPUT"
