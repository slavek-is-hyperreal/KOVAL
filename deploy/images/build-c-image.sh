#!/bin/bash
# Build the KOVAL C/C++ guest image: Debian 13 (trixie) with gcc 14, clang/LLVM 19 and cmake, plus the
# SWARog pass plugin built inside the image against exactly that LLVM (Debian's llvm-19-dev, shared
# libLLVM-19). Output is a squashfs with a new, versioned name; an existing image is never overwritten.
#
# Needs no root: mmdebstrap runs with --mode=unshare ONLY (needs setuid newuidmap/newgidmap = package
# uidmap). chrootless, fakechroot and fakeroot modes are never used.
#
# Inputs (arguments or environment variables):
#   KEYRING     Debian archive keyring (gpg keyring file); only the pinned RSA-4096 trixie archive keys
#               are taken from it (Ed25519 keys are not used: 256-bit curves are treated as broken)  [required]
#   MMDEBSTRAP  path to the mmdebstrap perl script (verified source checkout)                     [required]
#   WORK        work/output directory (default: <repo>/build/c-image; must not hold a previous stage dir)
#   TMPDIR      temp dir (default: $WORK/tmp)
#   MIRROR / SECURITY_MIRROR  Debian mirrors (defaults deb.debian.org / security.debian.org)
#   SNAPSHOT    optional snapshot.debian.org timestamp (e.g. 20261217T000000Z): both mirrors are taken
#               from the snapshot, which makes the package set reproducible
#   LLVM_PKG_VERSION  required version of clang-19 / llvm-19-dev (default 1:19.1.7-3+b1); the build fails
#               on any other version, because the plugin must match the compiler exactly
#   SWAROG_CTEST  1 (default) runs SWARog's ctest without Intel SDE inside the image build; 0 skips it
#   EXTRA_PACKAGES  comma-separated extra Debian packages
#   SOURCE_DATE_EPOCH  file time normalisation (default 1795252544 = trixie InRelease date)
# Usage: build-c-image.sh [KEYRING MMDEBSTRAP]
#
# The SWARog source is the committed tree of swarog/ at HEAD (git archive); the script refuses a dirty
# swarog/ directory, so the recorded commit is exactly what was built.
#
# Output: $WORK/koval-c-swarog-<commit12>-trixie.squashfs, .sha256, .packages (dpkg), .swarog.json
#         (plugin manifest, also in the image at /etc/koval/swarog.json), .keys (archive keys used).
set -euo pipefail
ulimit -c 0
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
KEYRING=${1:-${KEYRING:-}}
MMDEBSTRAP=${2:-${MMDEBSTRAP:-}}
[ -n "$KEYRING" ] && [ -f "$KEYRING" ] || { echo "KEYRING (arg 1 or env) must be a keyring file" >&2; exit 2; }
[ -n "$MMDEBSTRAP" ] && [ -f "$MMDEBSTRAP" ] || { echo "MMDEBSTRAP (arg 2 or env) must be the mmdebstrap script" >&2; exit 2; }
KEYRING=$(realpath -e "$KEYRING"); MMDEBSTRAP=$(realpath -e "$MMDEBSTRAP")
WORK=${WORK:-$REPO/build/c-image}
mkdir -p "$WORK"; WORK=$(realpath -e "$WORK")
export TMPDIR=${TMPDIR:-$WORK/tmp}; mkdir -p "$TMPDIR"
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1795252544}
LLVM_PKG_VERSION=${LLVM_PKG_VERSION:-1:19.1.7-3+b1}
SWAROG_CTEST=${SWAROG_CTEST:-1}
if [ -n "${SNAPSHOT:-}" ]; then
  [[ "$SNAPSHOT" =~ ^[0-9]{8}T[0-9]{6}Z$ ]] || { echo "SNAPSHOT must look like 20261217T000000Z" >&2; exit 2; }
  MIRROR=${MIRROR:-http://snapshot.debian.org/archive/debian/$SNAPSHOT}
  SECURITY_MIRROR=${SECURITY_MIRROR:-http://snapshot.debian.org/archive/debian-security/$SNAPSHOT}
fi
MIRROR=${MIRROR:-http://deb.debian.org/debian}
SECURITY_MIRROR=${SECURITY_MIRROR:-http://security.debian.org/debian-security}
# Debian Archive Automatic Signing Key (13/trixie) and Security Archive Automatic Signing Key (13/trixie).
ARCHIVE_KEYS=(04B54C3CDCA79751B16BC6B5225629DF75B188BD 5E04A1E3223A19A20706E20F9904613D4CCE68C6)

# ---- 1. SWARog source: the committed swarog/ tree at HEAD ----
cd "$REPO"
[ -z "$(git status --porcelain -- swarog)" ] || { echo "swarog/ has uncommitted changes; commit them first" >&2; exit 2; }
COMMIT=$(git rev-parse HEAD)
C12=${COMMIT:0:12}
OUT=$WORK/koval-c-swarog-$C12-trixie
STAGE=$WORK/stage-$C12
for f in "$OUT.squashfs" "$OUT.tar"; do
  [ ! -e "$f" ] || { echo "$f exists; images are never overwritten (remove it yourself or commit a change)" >&2; exit 2; }
done
[ ! -e "$STAGE" ] || { echo "$STAGE exists from a previous run; remove it first" >&2; exit 2; }
mkdir -p "$STAGE/etc/koval" "$STAGE/usr/lib/koval/swarog/bin"
git archive --format=tar --prefix=swarog/ "$COMMIT:swarog" > "$STAGE/swarog-src.tar"
# the fixture used for the smoke test is part of the same commit
git archive --format=tar --prefix=fixture/ "$COMMIT" server/tests/fixtures/c/cmake-avx2 > "$STAGE/fixture.tar"
SRC_SHA=$(sha256sum "$STAGE/swarog-src.tar" | cut -d' ' -f1)
echo "SWARog source: commit $COMMIT, git archive sha256 $SRC_SHA"

# ---- 2. archive keys: only the pinned RSA-4096 keys, fingerprints checked ----
export GNUPGHOME=$WORK/gnupg-$C12; mkdir -p -m 700 "$GNUPGHOME"
gpg --batch --quiet --import "$KEYRING" 2>/dev/null
KEYS_OUT=$STAGE/archive-keys.gpg
: > "$OUT.keys"
for fpr in "${ARCHIVE_KEYS[@]}"; do
  line=$(gpg --batch --with-colons --fingerprint "$fpr" 2>/dev/null | awk -F: '$1=="pub"{print $3":"$4; exit}')
  [ "$line" = "4096:1" ] || { echo "archive key $fpr missing from KEYRING or not RSA-4096 (got '${line:-none}')" >&2; exit 1; }
  echo "$fpr rsa4096" >> "$OUT.keys"
done
gpg --batch --export "${ARCHIVE_KEYS[@]}" > "$KEYS_OUT"
echo "archive keys: ${ARCHIVE_KEYS[*]} (RSA-4096)"

# ---- 3. files copied into the image ----
for t in cc c++; do
  drv=clang-19; [ "$t" = c++ ] && drv=clang++-19
  cat > "$STAGE/usr/lib/koval/swarog/bin/$t" <<WRAP
#!/bin/sh
# KOVAL: clang 19 with the SWARog pass plugin. Target, opt-ins and report come from the
# environment set by the server (SWAROG_TARGET_CPU, SWAROG_TARGET_FEATURES, SWAROG_ALLOW,
# SWAROG_REPORT). -Wno-unused-command-line-argument: the plugin flag is unused when linking.
exec /usr/bin/$drv -fpass-plugin=/usr/lib/koval/swarog/SWARogLower-llvm19.so -Wno-unused-command-line-argument "\$@"
WRAP
  chmod 755 "$STAGE/usr/lib/koval/swarog/bin/$t"
done

# ---- 4. Debian rootfs via mmdebstrap --mode=unshare; SWARog built and tested inside ----
SHIM=$WORK/shim; mkdir -p "$SHIM"
TARFILTER=$(dirname "$MMDEBSTRAP")/tarfilter
if [ -f "$TARFILTER" ]; then ln -sfn "$TARFILTER" "$SHIM/mmtarfilter"; fi
export PATH=$SHIM:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
PKGS=bash,coreutils,tar,gzip,xz-utils,ca-certificates,git,build-essential,pkg-config,clang,lld,llvm,cmake
PKGS+=,clang-19,llvm-19-dev,python3
# rustc compiles SWARog's bitcode helpers (swarog/docs/helpers.md). Debian 13's rustc uses the libllvm19
# package itself, so the bitcode comes from the plugin's own LLVM. Build-only: the hook below purges it.
BUILD_PKGS=rustc
[ -z "${EXTRA_PACKAGES:-}" ] || PKGS+=,$EXTRA_PACKAGES
CHROOT_PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
# Hook scripts run by mmdebstrap with the rootfs as $1 (inside the user namespace).
cat > "$STAGE/hook-swarog.sh" <<HOOK
#!/bin/sh
set -eu
R=\$1
for p in clang-19 llvm-19-dev libllvm19; do
  v=\$(dpkg-query --admindir="\$R/var/lib/dpkg" -W -f '\${Version}' \$p)
  [ "\$v" = "$LLVM_PKG_VERSION" ] || { echo "\$p is \$v, expected $LLVM_PKG_VERSION" >&2; exit 1; }
done
mkdir -p "\$R/tmp/swb"
tar -xf "\$R/tmp/swarog-src.tar" -C "\$R/tmp/swb"
tar -xf "\$R/tmp/fixture.tar" -C "\$R/tmp/swb"
chroot "\$R" env -i PATH=$CHROOT_PATH HOME=/tmp TMPDIR=/tmp sh -euc '
  cd /tmp/swb
  cmake -S swarog -B build -DLLVM_DIR=/usr/lib/llvm-19/lib/cmake/llvm -DCMAKE_BUILD_TYPE=Release \
        -DSWAROG_HELPER_RUSTC=/usr/bin/rustc -DSWAROG_COMMIT=$COMMIT > cmake.log
  cmake --build build -j2 > build.log
  install -D -m 644 build/SWARogLower-llvm19.so /usr/lib/koval/swarog/SWARogLower-llvm19.so
  # smoke test: the AVX2 fixture kernel through the wrapper for Ivy Bridge, -O0 and -O2
  for o in O0 O2; do
    mkdir -p rep.\$o
    SWAROG_TARGET_CPU=ivybridge SWAROG_REPORT=/tmp/swb/rep.\$o /usr/lib/koval/swarog/bin/cc -\$o -mavx2 \
      -c fixture/server/tests/fixtures/c/cmake-avx2/src/kernel.c -o k.\$o.o
    /usr/lib/koval/swarog/bin/cc -\$o -mavx fixture/server/tests/fixtures/c/cmake-avx2/src/main.c k.\$o.o -o t.\$o
    bash swarog/tools/check-isa.sh k.\$o.o ivb > isa.\$o.txt
    grep -q "outside ivb: 0" isa.\$o.txt
    grep -q "llvm.x86.avx2.permd" rep.\$o/*.json
  done
  if [ "$SWAROG_CTEST" = 1 ]; then
    ctest --test-dir build -E swarog-mutation --output-on-failure > ctest.log 2>&1 || { tail -50 ctest.log; exit 1; }
    tail -3 ctest.log
  fi
'
# The plugin holds the bitcode; the image must not offer a Rust toolchain it does not declare.
helper=\$(sed -n 's/^const char HelperCompiler\[\] = "\(.*\)";/\1/p' "\$R/tmp/swb/build/generated/SWARogHelpers.inc")
case "\$helper" in *", LLVM 19."*) ;; *) echo "the helpers were not built with LLVM 19: '\$helper'" >&2; exit 1;; esac
rust=\$(dpkg-query --admindir="\$R/var/lib/dpkg" -W -f '\${source:Package} \${Package}\n' | sed -n 's/^rustc //p')
chroot "\$R" env -i PATH=$CHROOT_PATH HOME=/tmp DEBIAN_FRONTEND=noninteractive dpkg --purge \$rust
chroot "\$R" env -i PATH=$CHROOT_PATH dpkg --audit > "\$R/tmp/swb/audit.txt"
[ ! -s "\$R/tmp/swb/audit.txt" ] || { cat "\$R/tmp/swb/audit.txt" >&2; exit 1; }
[ ! -e "\$R/usr/bin/rustc" ] && [ ! -e "\$R/usr/lib/rustlib" ] || { echo "rustc is still in the image" >&2; exit 1; }
v=\$(chroot "\$R" /usr/bin/clang-19 --version | sed -n "s/.*clang version \\([0-9.]*\\).*/\\1/p" | head -1)
sha=\$(sha256sum "\$R/usr/lib/koval/swarog/SWARogLower-llvm19.so" | cut -d" " -f1)
smoke="cmake-avx2 kernel for ivybridge at -O0 and -O2: 0 instructions outside ivb (check-isa.sh)"
[ "$SWAROG_CTEST" = 1 ] && smoke="\$smoke; ctest without SDE (no mutation test): \$(tail -3 "\$R/tmp/swb/ctest.log" | grep -o "[0-9]*% tests passed.*" || true)"
ver=\$(sed -n 's/^#define SWAROG_VERSION "\\(.*\\)"/\\1/p' "\$R/tmp/swb/swarog/lib/SWARogLower.cpp")
printf '{\n  "swarog_version": "%s",\n  "commit": "%s",\n  "source_sha256": "%s",\n  "llvm_version": "%s",\n  "llvm_package": "%s",\n  "helper_compiler": "%s",\n  "plugin_path": "/usr/lib/koval/swarog/SWARogLower-llvm19.so",\n  "plugin_sha256": "%s",\n  "smoke_test": "%s"\n}\n' \
  "\$ver" "$COMMIT" "$SRC_SHA" "\$v" "$LLVM_PKG_VERSION" "\$helper" "\$sha" "\$smoke" > "\$R/etc/koval/swarog.json"
rm -r "\$R/tmp/swb" "\$R/tmp/swarog-src.tar" "\$R/tmp/fixture.tar"
HOOK
chmod 755 "$STAGE/hook-swarog.sh"

rm -f "$OUT.tar"
perl "$MMDEBSTRAP" --mode=unshare --variant=minbase --keyring="$KEYS_OUT" --include="$PKGS,$BUILD_PKGS" \
  --aptopt='Acquire::Languages "none"' \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/doc/*' \
  --dpkgopt='path-include=/usr/share/doc/*/copyright' --dpkgopt='path-exclude=/usr/share/info/*' \
  --dpkgopt='path-exclude=/usr/share/locale/*' \
  --customize-hook="copy-in $STAGE/usr /" \
  --customize-hook='mkdir -p "$1/etc/koval"' \
  --customize-hook="upload $STAGE/swarog-src.tar /tmp/swarog-src.tar" \
  --customize-hook="upload $STAGE/fixture.tar /tmp/fixture.tar" \
  --customize-hook="$STAGE/hook-swarog.sh \"\$1\"" \
  --customize-hook='dpkg-query --admindir="$1/var/lib/dpkg" -W > "$1/etc/koval/packages.txt"' \
  "trixie" "$OUT.tar" \
  "deb $MIRROR trixie main" "deb $MIRROR trixie-updates main" "deb $SECURITY_MIRROR trixie-security main"

tar -xOf "$OUT.tar" ./etc/koval/packages.txt > "$OUT.packages"
tar -xOf "$OUT.tar" ./etc/koval/swarog.json > "$OUT.swarog.json"
cat "$OUT.swarog.json"

# ---- 5. squashfs (zstd); SOURCE_DATE_EPOCH (exported above) normalises all file and fs times ----
mksquashfs - "$OUT.squashfs" -tar -comp zstd -Xcompression-level 15 -processors 2 \
  -root-uid 0 -root-gid 0 -root-mode 755 -noappend < "$OUT.tar" >/dev/null
rm -f "$OUT.tar"
sha256sum "$OUT.squashfs" | tee "$OUT.sha256"
echo "built $OUT.squashfs"
