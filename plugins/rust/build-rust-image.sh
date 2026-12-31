#!/bin/bash
# Build the KOVAL Rust plugin guest image: Debian 13 (trixie) + a pinned Rust toolchain, as a squashfs,
# plus the SWARog pass plugin and its RUSTC_WRAPPER (plugins/swarog/docs/koval-integration.md, "Rust builds").
# The plugin is compiled inside the image against the LLVM sources of exactly this rustc: the
# src/llvm-project tree of the release's source tarball, whose hash comes from the signed channel manifest.
# An existing image is never overwritten.
#
# Needs no root: mmdebstrap runs with --mode=unshare ONLY (needs setuid newuidmap/newgidmap = package
# uidmap). chrootless, fakechroot and fakeroot modes are never used.
#
# Inputs (arguments or environment variables):
#   KEYRING     verified Debian trixie archive keyring (gpg keyring file)        [required]
#   MMDEBSTRAP  path to the mmdebstrap perl script (verified source checkout)    [required]
#   RUSTUP      path to a rustup binary (default: rustup from PATH)
#   RUST_VERSION  toolchain channel version (default 1.101.0)
#   WORK        work/output directory (default: <repo>/build/rust-image; must not hold a previous stage dir)
#   TMPDIR      temp dir (default: $WORK/tmp)
#   MIRROR / SECURITY_MIRROR  Debian mirrors (defaults deb.debian.org / security.debian.org)
#   EXTRA_PACKAGES  comma-separated extra Debian packages
#   SWAROG      1 (default) builds SWARog into the image; 0 leaves an empty folder, onto which KOVAL puts the files of the
#               plugin `swarog` for the builds that need it (plugins/swarog/build.sh)
#   RUSTC_SRC   an already downloaded rustc-<ver>-src.tar.xz (its hash is checked either way)
#   SOURCE_DATE_EPOCH  file time normalisation (default 1795252544 = trixie InRelease date)
# Usage: build-rust-image.sh [KEYRING MMDEBSTRAP]
#
# The SWARog source and the smoke-test fixture are the committed trees at HEAD (git archive); the script
# refuses uncommitted changes in them, so the recorded commit is exactly what was built.
#
# Output: $WORK/koval-rust-<ver>-swarog-<commit12>-trixie.squashfs, .sha256, .packages (dpkg),
#         .toolchain (rustup components), .swarog.json (plugin manifest, also in the image at
#         /etc/koval/swarog.json), $WORK/manifest/ (Rust channel manifest, its sha256 and signature, key fingerprint).
set -euo pipefail
ulimit -c 0
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
KEYRING=${1:-${KEYRING:-}}
MMDEBSTRAP=${2:-${MMDEBSTRAP:-}}
[ -n "$KEYRING" ] && [ -f "$KEYRING" ] || { echo "KEYRING (arg 1 or env) must be a keyring file" >&2; exit 2; }
[ -n "$MMDEBSTRAP" ] && [ -f "$MMDEBSTRAP" ] || { echo "MMDEBSTRAP (arg 2 or env) must be the mmdebstrap script" >&2; exit 2; }
KEYRING=$(realpath -e "$KEYRING"); MMDEBSTRAP=$(realpath -e "$MMDEBSTRAP")
RUSTUP=${RUSTUP:-$(command -v rustup || true)}
[ -n "$RUSTUP" ] && [ -x "$RUSTUP" ] || { echo "rustup not found (set RUSTUP)" >&2; exit 2; }
RUST_VERSION=${RUST_VERSION:-1.101.0}
WORK=${WORK:-$REPO/build/rust-image}
mkdir -p "$WORK"; WORK=$(realpath -e "$WORK")
export TMPDIR=${TMPDIR:-$WORK/tmp}; mkdir -p "$TMPDIR"
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1795252544}
MIRROR=${MIRROR:-http://deb.debian.org/debian}
SECURITY_MIRROR=${SECURITY_MIRROR:-http://security.debian.org/debian-security}
DIST=https://static.rust-lang.org/dist
EXPECTED_FPR=${RUST_KEY_FPR:-108F66205EAEB0AAA8DD5E1C85AB96E6FA1BE5FE}   # Rust release signing key
RUST_TARGETS=(x86_64-unknown-linux-gnu x86_64-unknown-linux-musl i686-unknown-linux-gnu i686-unknown-linux-musl
              aarch64-unknown-linux-gnu armv7-unknown-linux-gnueabihf arm-unknown-linux-gnueabihf wasm32-unknown-unknown)
HOST_TRIPLE=x86_64-unknown-linux-gnu
FIXTURE=core/server/tests/fixtures/rust/avx2-demo
SWAROG=${SWAROG:-1}
case "$SWAROG" in 0|1) ;; *) echo "SWAROG must be 0 or 1" >&2; exit 2 ;; esac
[ "$SWAROG" = 0 ] || [ -z "$(git -C "$REPO" status --porcelain -- plugins/swarog "$FIXTURE")" ] || { echo "plugins/swarog/ or $FIXTURE has uncommitted changes; commit them first" >&2; exit 2; }
COMMIT=$(git -C "$REPO" rev-parse HEAD)
OUT=$WORK/koval-rust-$RUST_VERSION-swarog-${COMMIT:0:12}-trixie
[ "$SWAROG" = 1 ] || OUT=$WORK/koval-rust-$RUST_VERSION-${COMMIT:0:12}-trixie
[ ! -e "$OUT.squashfs" ] || { echo "$OUT.squashfs exists; images are never overwritten" >&2; exit 2; }
STAGE=$WORK/stage
[ ! -e "$STAGE" ] || { echo "$STAGE exists from a previous run; remove it first" >&2; exit 2; }
mkdir -p "$STAGE/opt/rust/rustup" "$STAGE/opt/rust/cargo" "$STAGE/etc/koval" "$STAGE/etc/profile.d" "$STAGE/usr/local/bin" "$WORK/manifest"

# ---- 1. Rust channel manifest: download, hash, verify detached signature against the pinned key ----
M=$WORK/manifest
for f in channel-rust-$RUST_VERSION.toml channel-rust-$RUST_VERSION.toml.asc; do curl -fsS -o "$M/$f" "$DIST/$f"; done
curl -fsS -o "$M/rust-key.gpg.ascii" https://static.rust-lang.org/rust-key.gpg.ascii
export GNUPGHOME=$WORK/gnupg; mkdir -p -m 700 "$GNUPGHOME"
gpg --batch --quiet --import "$M/rust-key.gpg.ascii" 2>/dev/null
gpg --batch --with-colons --fingerprint | awk -F: '$1=="fpr"{print $10}' | grep -qx "$EXPECTED_FPR" \
  || { echo "imported key does not have fingerprint $EXPECTED_FPR" >&2; exit 1; }
VALID=$(gpg --batch --status-fd 1 --verify "$M/channel-rust-$RUST_VERSION.toml.asc" "$M/channel-rust-$RUST_VERSION.toml" 2>/dev/null \
        | awk '$2=="VALIDSIG"{print $NF}')
[ "$VALID" = "$EXPECTED_FPR" ] || { echo "manifest signature not valid for $EXPECTED_FPR (got '${VALID:-none}')" >&2; exit 1; }
MANIFEST_SHA=$(sha256sum "$M/channel-rust-$RUST_VERSION.toml" | cut -d' ' -f1)
echo "$MANIFEST_SHA  channel-rust-$RUST_VERSION.toml" > "$M/channel-rust-$RUST_VERSION.toml.sha256.local"
echo "manifest sha256 $MANIFEST_SHA, signature OK ($EXPECTED_FPR)"

# ---- 2. install the toolchain with a private RUSTUP_HOME laid out as it will be in the image ----
export RUSTUP_HOME=$STAGE/opt/rust/rustup CARGO_HOME=$STAGE/opt/rust/cargo
unset RUSTUP_TOOLCHAIN RUSTUP_DIST_SERVER
TARGETS_CSV=$(IFS=,; echo "${RUST_TARGETS[*]}")
"$RUSTUP" toolchain install "$RUST_VERSION" --profile minimal --no-self-update -c llvm-tools -t "$TARGETS_CSV"
TC=$RUSTUP_HOME/toolchains/$RUST_VERSION-$HOST_TRIPLE
# rustup records the first 20 hex chars of the manifest hash it used; it must match the signed manifest
RH=$(cat "$RUSTUP_HOME"/update-hashes/* )
[ "$RH" = "${MANIFEST_SHA:0:${#RH}}" ] || { echo "rustup used a different manifest than the verified one" >&2; exit 1; }
rmdir "$RUSTUP_HOME/tmp" "$RUSTUP_HOME/downloads" 2>/dev/null || true
LLVM_PROFDATA=$TC/lib/rustlib/$HOST_TRIPLE/bin/llvm-profdata
RUSTC_VV=$("$TC/bin/rustc" -vV); CARGO_VV=$("$TC/bin/cargo" -vV)
RUSTC_LLVM=$(sed -n 's/^LLVM version: *\([0-9]*\)\..*/\1/p' <<<"$RUSTC_VV")
PD_LLVM=$("$LLVM_PROFDATA" --version | sed -n 's/.*LLVM version \([0-9]*\)\..*/\1/p')
[ -n "$RUSTC_LLVM" ] && [ "$RUSTC_LLVM" = "$PD_LLVM" ] || { echo "llvm-profdata LLVM ($PD_LLVM) != rustc LLVM ($RUSTC_LLVM)" >&2; exit 1; }
cp "$M/channel-rust-$RUST_VERSION.toml" "$STAGE/etc/koval/channel-rust-$RUST_VERSION.toml"

# ---- 2b. SWARog: sources of the plugin, and of the LLVM this rustc was built with ----
SWAROG_HOOK=()
if [ "$SWAROG" = 0 ]; then
mkdir -p "$STAGE/usr/lib/koval/swarog"
echo "an image without SWARog"
else
SWSTAGE=$WORK/swarog-stage
[ ! -e "$SWSTAGE" ] || { echo "$SWSTAGE exists from a previous run; remove it first" >&2; exit 2; }
mkdir -p "$SWSTAGE/llvm"
git -C "$REPO" archive --format=tar --prefix=swarog/ "$COMMIT:plugins/swarog" > "$SWSTAGE/swarog-src.tar"
git -C "$REPO" archive --format=tar --prefix=fixture/ "$COMMIT:$FIXTURE" > "$SWSTAGE/fixture.tar"
SWAROG_SRC_SHA=$(sha256sum "$SWSTAGE/swarog-src.tar" | cut -d' ' -f1)
SWAROG_SRC_TREE=$(git -C "$REPO" rev-parse --verify "$COMMIT:plugins/swarog") # the same content has the same id in every commit
read -r SRC_URL SRC_SHA < <(python3 -I - "$M/channel-rust-$RUST_VERSION.toml" <<'PY'
import sys, tomllib
m = tomllib.load(open(sys.argv[1], "rb"))
[a] = [a for a in m["artifacts"]["source-code"]["target"]["*"] if a["url"].endswith("-src.tar.xz")]
print(a["url"], a["hash-sha256"])
PY
)
[ -n "$SRC_URL" ] && [ ${#SRC_SHA} = 64 ] || { echo "no source tarball in the channel manifest" >&2; exit 1; }
if [ -z "${RUSTC_SRC:-}" ]; then RUSTC_SRC=$WORK/rustc-$RUST_VERSION-src.tar.xz; curl -fsS -o "$RUSTC_SRC" "$SRC_URL"; fi
echo "$SRC_SHA  $RUSTC_SRC" | sha256sum -c --quiet
# libc/: LLVM's Support library uses its shared headers.
tar -xJf "$RUSTC_SRC" -C "$SWSTAGE/llvm" --strip-components=1 "rustc-$RUST_VERSION-src/git-commit-hash" \
  "rustc-$RUST_VERSION-src/src/llvm-project"/{llvm,cmake,third-party,libc}
RUSTC_COMMIT=$(sed -n 's/^commit-hash: //p' <<<"$RUSTC_VV")
[ "$(cat "$SWSTAGE/llvm/git-commit-hash")" = "$RUSTC_COMMIT" ] || { echo "source tarball is not of rustc commit $RUSTC_COMMIT" >&2; exit 1; }
tar -cf "$SWSTAGE/llvm-src.tar" -C "$SWSTAGE/llvm/src" llvm-project
RUSTC_LLVM_FULL=$(sed -n 's/^LLVM version: *//p' <<<"$RUSTC_VV")
echo "SWARog source: commit $COMMIT; LLVM $RUSTC_LLVM_FULL sources: rustc $RUSTC_COMMIT, tarball sha256 $SRC_SHA"
cp "$HERE/swarog-rust-in-image.sh" "$SWSTAGE/in-image.sh"
cat > "$SWSTAGE/hook.sh" <<HOOK
#!/bin/sh
# Run by mmdebstrap with the rootfs as \$1 (inside the user namespace).
set -eu
mkdir "\$1/tmp/sw"
cp "$SWSTAGE/swarog-src.tar" "$SWSTAGE/fixture.tar" "$SWSTAGE/llvm-src.tar" "$SWSTAGE/in-image.sh" "\$1/tmp/sw/"
chroot "\$1" env -i HOME=/tmp/sw TMPDIR=/tmp/sw PATH=/usr/sbin:/usr/bin:/sbin:/bin \
  COMMIT=$COMMIT SOURCE_SHA256=$SWAROG_SRC_SHA SOURCE_TREE=$SWAROG_SRC_TREE RUSTC_COMMIT=$RUSTC_COMMIT RUSTC_SRC_SHA256=$SRC_SHA \
  LLVM_VERSION=$RUSTC_LLVM_FULL LLVM_SUFFIX=-rust-$RUST_VERSION-stable bash /tmp/sw/in-image.sh
rm -r "\$1/tmp/sw"
HOOK
chmod 755 "$SWSTAGE/hook.sh"
SWAROG_HOOK=("--customize-hook=$SWSTAGE/hook.sh \"\$1\"")
fi

# ---- 3. image metadata files ----
IMG_TC=/opt/rust/rustup/toolchains/$RUST_VERSION-$HOST_TRIPLE
cat > "$STAGE/etc/profile.d/koval-rust.sh" <<PROF
# KOVAL rust plugin: real toolchain binaries (no rustup proxies), no network needed.
# /usr/local/bin comes first so that llvm-profdata is the toolchain's (Debian's LLVM 19 does not match rustc's LLVM).
export RUSTUP_HOME=/opt/rust/rustup
export CARGO_HOME=\${CARGO_HOME:-/opt/rust/cargo}
export PATH=$IMG_TC/bin:/usr/local/bin:\$PATH
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/aarch64-linux-gnu-gcc
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=/usr/bin/arm-linux-gnueabihf-gcc
export CARGO_TARGET_ARM_UNKNOWN_LINUX_GNUEABIHF_LINKER=/usr/bin/arm-linux-gnueabihf-gcc
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=/usr/bin/musl-gcc
export CARGO_TARGET_I686_UNKNOWN_LINUX_MUSL_LINKER=/usr/local/bin/i686-linux-musl-gcc
PROF
printf '#!/bin/sh\nexec gcc -m32 "$@"\n' > "$STAGE/usr/local/bin/i686-linux-musl-gcc"; chmod 755 "$STAGE/usr/local/bin/i686-linux-musl-gcc"
ln -s "${LLVM_PROFDATA#"$STAGE"}" "$STAGE/usr/local/bin/llvm-profdata"
RUSTC_VV=$RUSTC_VV CARGO_VV=$CARGO_VV LLVM_PROFDATA=${LLVM_PROFDATA#"$STAGE"} TARGETS_CSV=$TARGETS_CSV \
  RUST_VERSION=$RUST_VERSION IMG_TC=$IMG_TC python3 -I - > "$STAGE/etc/koval/plugin.json" <<'PY'
import json, os
t = os.environ["TARGETS_CSV"].split(",")
lk = {"aarch64-unknown-linux-gnu": "/usr/bin/aarch64-linux-gnu-gcc",
      "armv7-unknown-linux-gnueabihf": "/usr/bin/arm-linux-gnueabihf-gcc",
      "arm-unknown-linux-gnueabihf": "/usr/bin/arm-linux-gnueabihf-gcc",
      "x86_64-unknown-linux-musl": "/usr/bin/musl-gcc",
      "i686-unknown-linux-musl": "/usr/local/bin/i686-linux-musl-gcc"}
tc = os.environ["IMG_TC"]
print(json.dumps({"id": "rust", "version": "1", "rust_version": os.environ["RUST_VERSION"],
  "rustc": os.environ["RUSTC_VV"], "cargo": os.environ["CARGO_VV"],
  "rustc_path": tc + "/bin/rustc", "cargo_path": tc + "/bin/cargo",
  "llvm_profdata": os.environ["LLVM_PROFDATA"], "targets": t, "linkers": lk,
  "env": {"RUSTUP_HOME": "/opt/rust/rustup", "CARGO_HOME": "/opt/rust/cargo"}}, indent=2))
PY
mkdir -p "$STAGE/etc/koval"

# ---- 4. Debian rootfs via mmdebstrap --mode=unshare, toolchain copied in ----
SHIM=$WORK/shim; mkdir -p "$SHIM"
TARFILTER=$(dirname "$MMDEBSTRAP")/tarfilter
if [ -f "$TARFILTER" ]; then ln -sfn "$TARFILTER" "$SHIM/mmtarfilter"; fi
export PATH=$SHIM:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
PKGS=bash,coreutils,tar,gzip,xz-utils,ca-certificates,git,build-essential,pkg-config,clang,lld,llvm,cmake
PKGS+=,gcc-aarch64-linux-gnu,gcc-arm-linux-gnueabihf,libc6-dev-arm64-cross,libc6-dev-armhf-cross,musl-tools,iproute2,procps,python3
# (python3: LLVM's and SWARog's CMake files need it)
# llvm-19-dev: swarog-as is linked with Debian's LLVM 19. Build-only: swarog-rust-in-image.sh purges it.
[ "$SWAROG" = 0 ] || PKGS+=,llvm-19-dev
# (libc6-dev-*-cross are only Recommends of the gcc cross packages; minbase skips Recommends, and linking needs crt1.o/libc)
[ -z "${EXTRA_PACKAGES:-}" ] || PKGS+=,$EXTRA_PACKAGES
rm -f "$OUT.tar"
perl "$MMDEBSTRAP" --mode=unshare --variant=minbase --keyring="$KEYRING" --include="$PKGS" \
  --aptopt='Acquire::Languages "none"' \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/doc/*' \
  --dpkgopt='path-include=/usr/share/doc/*/copyright' --dpkgopt='path-exclude=/usr/share/info/*' \
  --dpkgopt='path-exclude=/usr/share/locale/*' \
  --customize-hook="copy-in $STAGE/opt /" \
  --customize-hook="copy-in $STAGE/etc /" \
  --customize-hook="copy-in $STAGE/usr /" \
  --customize-hook='for f in /usr/bin/aarch64-linux-gnu-gcc /usr/bin/arm-linux-gnueabihf-gcc /usr/bin/musl-gcc /usr/bin/ip /usr/bin/ps; do test -x "$1$f" || { echo "missing $f" >&2; exit 1; }; done' \
  "${SWAROG_HOOK[@]}" \
  --customize-hook='dpkg-query --admindir="$1/var/lib/dpkg" -W > "$1/etc/koval/packages.txt"' \
  "trixie" "$OUT.tar" \
  "deb $MIRROR trixie main" "deb $MIRROR trixie-updates main" "deb $SECURITY_MIRROR trixie-security main"

tar -xOf "$OUT.tar" ./etc/koval/packages.txt > "$OUT.packages"
[ "$SWAROG" = 0 ] || tar -xOf "$OUT.tar" ./etc/koval/swarog.json | tee "$OUT.swarog.json"

# ---- 5. squashfs (zstd); SOURCE_DATE_EPOCH (exported above) normalises all file and fs times ----
mksquashfs - "$OUT.squashfs" -tar -comp zstd -Xcompression-level 15 -processors 2 \
  -root-uid 0 -root-gid 0 -root-mode 755 -noappend < "$OUT.tar" >/dev/null
sha256sum "$OUT.squashfs" | tee "$OUT.sha256"
find "$RUSTUP_HOME/toolchains" -path '*lib/rustlib/manifest-*' -type f -printf '%f\n' | sort > "$OUT.toolchain"
{ echo "rust $RUST_VERSION manifest sha256 $MANIFEST_SHA signed by $EXPECTED_FPR"; } >> "$OUT.toolchain"
echo "built $OUT.squashfs"
