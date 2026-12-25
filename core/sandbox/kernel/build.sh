#!/bin/bash
# Build the KOVAL guest kernel from kernel.org sources:  core/sandbox/kernel/build.sh OUTDIR
# Needs: curl gpg xz gcc 13, make flex bison bc libelf-dev libssl-dev. No root.
# Output: OUTDIR/vmlinux, OUTDIR/vmlinux.sha256
set -euo pipefail
ulimit -c 0
VERSION=6.18.68   # raise it together with SHA256 and, if olddefconfig says so, config
SHA256=9d7f704852de64d324b3583de3c639762895dfb4a00ef788a7109ac6591e340b   # of linux-$VERSION.tar.xz
KEY_FPR=647F28654894E3BD457199BE38DBBDC86092693E   # Greg Kroah-Hartman, RSA-4096; public key: gregkh.asc
GCC_MAJOR=13
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:?usage: build.sh OUTDIR}; mkdir -p "$OUT"; OUT=$(realpath -e "$OUT")
W=$(mktemp -d "${TMPDIR:-/tmp}/kbuild.XXXXXX"); trap 'rm -rf -- "$W"' EXIT
[ "$(gcc -dumpversion | cut -d. -f1)" = "$GCC_MAJOR" ] || { echo "gcc $GCC_MAJOR is needed (the config and the image table name it)" >&2; exit 1; }
BASE=https://cdn.kernel.org/pub/linux/kernel/v${VERSION%%.*}.x
curl -fsSL --retry 3 -o "$W/linux.tar.xz" "$BASE/linux-$VERSION.tar.xz"
curl -fsSL --retry 3 -o "$W/linux.tar.sign" "$BASE/linux-$VERSION.tar.sign"
echo "$SHA256  $W/linux.tar.xz" | sha256sum -c -
export GNUPGHOME=$W/gnupg; mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --import "$HERE/gregkh.asc"
# the signature is over the uncompressed tar
valid=$(xz -dc "$W/linux.tar.xz" | gpg --batch --status-fd 1 --verify "$W/linux.tar.sign" - 2>/dev/null | awk '$2=="VALIDSIG"{print $NF}')
[ "$valid" = "$KEY_FPR" ] || { echo "kernel signature not valid for $KEY_FPR (got '${valid:-none}')" >&2; exit 1; }
tar -xJf "$W/linux.tar.xz" -C "$W"
S=$W/linux-$VERSION
cp "$HERE/config" "$S/.config"
export KBUILD_BUILD_TIMESTAMP='2026-01-01 00:00:00 UTC' KBUILD_BUILD_USER=koval KBUILD_BUILD_HOST=koval
# RUSTC=false: the config must not depend on a rustc that happens to be in PATH
make -C "$S" RUSTC=false olddefconfig > /dev/null
# lines that only describe the tools may differ; anything else means the committed config is not what gets built
strip() { grep -E '^(CONFIG_|# CONFIG_)' "$1" | grep -vE '^(# )?CONFIG_(CC_|GCC_|AS_|LD_|RUSTC|CLANG|LLD_|PAHOLE|TOOLS_SUPPORT)' | sort; }
diff <(strip "$HERE/config") <(strip "$S/.config") || { echo "olddefconfig changed the committed config (above): update core/sandbox/kernel/config on purpose" >&2; exit 1; }
make -C "$S" RUSTC=false -j"$(nproc)" vmlinux > "$W/build.log" 2>&1 || { tail -80 "$W/build.log" >&2; exit 1; }
cp "$S/vmlinux" "$OUT/vmlinux"
sha256sum "$OUT/vmlinux" | tee "$OUT/vmlinux.sha256"
