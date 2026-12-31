#!/bin/bash
# Build the KOVAL C/C++ guest image: Debian 13 (trixie) with gcc 14, clang/LLVM 19 and cmake, plus the
# SWARog pass plugin built inside the image against exactly that LLVM (Debian's llvm-19-dev, shared
# libLLVM-19), and the 32-bit x86 (i686) toolchain: gcc-multilib and a Debian 12 (bookworm) i386 sysroot,
# so that 32-bit results run on Debian 12 (plugins/c/i686/, docs/plugins.md). Output is a squashfs with a new, versioned name; an existing image is never overwritten.
#
# Needs no root: mmdebstrap runs with --mode=unshare ONLY (needs setuid newuidmap/newgidmap = package
# uidmap). chrootless, fakechroot and fakeroot modes are never used.
#
# Inputs (arguments or environment variables):
#   KEYRING     Debian archive keyring (gpg keyring file); only the pinned RSA-4096 trixie archive keys
#               are taken from it (Ed25519 keys are not used: 256-bit curves are treated as broken)  [required]
#   MMDEBSTRAP  path to the mmdebstrap perl script (verified source checkout)                     [required]
#   BOOKWORM_KEYRING  keyring with the Debian 12 archive keys, for the i386 sysroot (default
#               /usr/share/keyrings/debian-archive-keyring.gpg); again only the pinned RSA-4096 keys are taken
#   WORK        work/output directory (default: <repo>/build/c-image; must not hold a previous stage dir)
#   TMPDIR      temp dir (default: $WORK/tmp)
#   MIRROR / SECURITY_MIRROR  Debian mirrors (defaults deb.debian.org / security.debian.org)
#   SNAPSHOT    optional snapshot.debian.org timestamp (e.g. 20261217T000000Z): both mirrors are taken
#               from the snapshot, which makes the package set reproducible
#   LLVM_PKG_VERSION  required version of clang-19 / llvm-19-dev (default 1:19.1.7-3+b1); the build fails
#               on any other version, because the plugin must match the compiler exactly
#   SWAROG      1 (default) builds SWARog into the image; 0 leaves two empty folders, onto which KOVAL puts the files of
#               the plugin `swarog` for the builds that need it (plugins/swarog/build.sh)
#   SWAROG_CTEST  1 (default) runs SWARog's ctest without Intel SDE inside the image build; 0 skips it
#   EXTRA_PACKAGES  comma-separated extra Debian packages
#   SOURCE_DATE_EPOCH  file time normalisation (default 1795252544 = trixie InRelease date)
# Usage: build-c-image.sh [KEYRING MMDEBSTRAP]
#
# The SWARog source is the committed tree of plugins/swarog/ at HEAD (git archive); the script refuses a dirty
# plugins/swarog/ directory, so the recorded commit is exactly what was built.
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
SWAROG=${SWAROG:-1}
case "$SWAROG" in 0|1) ;; *) echo "SWAROG must be 0 or 1" >&2; exit 2 ;; esac
if [ -n "${SNAPSHOT:-}" ]; then
  [[ "$SNAPSHOT" =~ ^[0-9]{8}T[0-9]{6}Z$ ]] || { echo "SNAPSHOT must look like 20261217T000000Z" >&2; exit 2; }
  MIRROR=${MIRROR:-http://snapshot.debian.org/archive/debian/$SNAPSHOT}
  SECURITY_MIRROR=${SECURITY_MIRROR:-http://snapshot.debian.org/archive/debian-security/$SNAPSHOT}
fi
MIRROR=${MIRROR:-http://deb.debian.org/debian}
SECURITY_MIRROR=${SECURITY_MIRROR:-http://security.debian.org/debian-security}
# Debian Archive Automatic Signing Key (13/trixie) and Security Archive Automatic Signing Key (13/trixie).
ARCHIVE_KEYS=(04B54C3CDCA79751B16BC6B5225629DF75B188BD 5E04A1E3223A19A20706E20F9904613D4CCE68C6)
# The same two keys of 12/bookworm (ftp-master.debian.org/keys.html).
BOOKWORM_KEYS=(B8B80B5B623EAB6AD8775C45B7C5D7D6350947F8 05AB90340C0C5E797F44A8C8254CF3B5AEC0A8F0)
BOOKWORM_KEYRING=${BOOKWORM_KEYRING:-/usr/share/keyrings/debian-archive-keyring.gpg}
[ -f "$BOOKWORM_KEYRING" ] || { echo "BOOKWORM_KEYRING must be a keyring file" >&2; exit 2; }
BOOKWORM_KEYRING=$(realpath -e "$BOOKWORM_KEYRING")
# What the sysroot holds: the C and C++ development files of Debian 12 for i386.
SYSROOT_PKGS=libc6-dev,libc6,libstdc++-12-dev,libstdc++6,libgcc-12-dev,libgcc-s1,linux-libc-dev,libcrypt-dev,libcrypt1,libgomp1,libatomic1,gcc-12-base

# ---- 1. SWARog source: the committed plugins/swarog/ tree at HEAD ----
cd "$REPO"
[ "$SWAROG" = 0 ] || [ -z "$(git status --porcelain -- plugins/swarog)" ] || { echo "plugins/swarog/ has uncommitted changes; commit them first" >&2; exit 2; }
COMMIT=$(git rev-parse HEAD)
C12=${COMMIT:0:12}
OUT=$WORK/koval-c-swarog-$C12-trixie
[ "$SWAROG" = 1 ] || OUT=$WORK/koval-c-$C12-trixie
STAGE=$WORK/stage-$C12
for f in "$OUT.squashfs" "$OUT.tar"; do
  [ ! -e "$f" ] || { echo "$f exists; images are never overwritten (remove it yourself or commit a change)" >&2; exit 2; }
done
[ ! -e "$STAGE" ] || { echo "$STAGE exists from a previous run; remove it first" >&2; exit 2; }
mkdir -p "$STAGE/etc/koval" "$STAGE/usr/lib/koval/swarog/bin"
[ "$SWAROG" = 0 ] || git archive --format=tar --prefix=swarog/ "$COMMIT:plugins/swarog" > "$STAGE/swarog-src.tar"
# the fixture used for the smoke test is part of the same commit
git archive --format=tar --prefix=fixture/ "$COMMIT" core/server/tests/fixtures/c/cmake-avx2 core/server/tests/fixtures/c/i686-make > "$STAGE/fixture.tar"
SRC_SHA='' SRC_TREE=''
if [ "$SWAROG" = 1 ]; then
  SRC_SHA=$(sha256sum "$STAGE/swarog-src.tar" | cut -d' ' -f1)
  SRC_TREE=$(git rev-parse --verify "$COMMIT:plugins/swarog") # the same content has the same id in every commit
  echo "SWARog source: commit $COMMIT, git archive sha256 $SRC_SHA"
else
  rmdir "$STAGE/usr/lib/koval/swarog/bin"
  echo "an image without SWARog"
fi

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

gpg --batch --quiet --import "$BOOKWORM_KEYRING" 2>/dev/null
BW_KEYS_OUT=$STAGE/bookworm-keys.gpg
for fpr in "${BOOKWORM_KEYS[@]}"; do
  line=$(gpg --batch --with-colons --fingerprint "$fpr" 2>/dev/null | awk -F: '$1=="pub"{print $3":"$4; exit}')
  [ "$line" = "4096:1" ] || { echo "archive key $fpr missing from BOOKWORM_KEYRING or not RSA-4096 (got '${line:-none}')" >&2; exit 1; }
  echo "$fpr rsa4096" >> "$OUT.keys"
done
gpg --batch --export "${BOOKWORM_KEYS[@]}" > "$BW_KEYS_OUT"

# ---- 3. files copied into the image ----
WRAPPERS=(cc c++); [ "$SWAROG" = 1 ] || WRAPPERS=()
for t in "${WRAPPERS[@]}"; do
  drv=clang-19; [ "$t" = c++ ] && drv=clang++-19
  cat > "$STAGE/usr/lib/koval/swarog/bin/$t" <<WRAP
#!/bin/sh
# KOVAL: clang 19 with the SWARog pass plugin. Target, opt-ins and report come from the
# environment set by the server (SWAROG_TARGET_CPU, SWAROG_TARGET_FEATURES, SWAROG_ALLOW,
# SWAROG_REPORT). -Wno-unused-command-line-argument: the plugin flag is unused when linking.
# swarog-cc: .s and .S files go through swarog-as (plugins/swarog/docs/assembly.md).
exec /usr/lib/koval/swarog/bin/swarog-cc /usr/bin/$drv -fpass-plugin=/usr/lib/koval/swarog/SWARogLower-llvm19.so -Wno-unused-command-line-argument "\$@"
WRAP
  chmod 755 "$STAGE/usr/lib/koval/swarog/bin/$t"
done

# the 32-bit toolchain: wrappers under the usual compiler names, and the CMake toolchain file
I686=$STAGE/usr/lib/koval/i686
mkdir -p "$I686/bin" "$I686/swarog" "$I686/sysroot"
install -m 755 "$HERE/i686/compiler" "$HERE/i686/as" "$HERE/i686/ld" "$I686/bin/"
install -m 644 "$HERE/i686/toolchain.cmake" "$I686/"
for n in gcc cc gcc-14 i686-linux-gnu-gcc i686-linux-gnu-gcc-14 g++ c++ g++-14 i686-linux-gnu-g++ i686-linux-gnu-g++-14 \
         clang clang-19 clang++ clang++-19 cpp cpp-14; do
  ln -s compiler "$I686/bin/$n"
done
for n in as ld; do ln -s "$n" "$I686/bin/i686-linux-gnu-$n"; done
for t in "${WRAPPERS[@]}"; do
  drv=clang-19; [ "$t" = c++ ] && drv=clang++-19
  cat > "$I686/swarog/$t" <<WRAP
#!/bin/sh
# KOVAL: the SWARog compiler of a 32-bit build (see /usr/lib/koval/swarog/bin and ../bin/compiler).
exec /usr/lib/koval/swarog/bin/swarog-cc /usr/bin/$drv --target=i686-linux-gnu --sysroot=/usr/lib/koval/i686/sysroot \\
  -fpass-plugin=/usr/lib/koval/swarog/SWARogLower-llvm19.so -Wno-unused-command-line-argument \$KOVAL_CC_FLAGS "\$@"
WRAP
  chmod 755 "$I686/swarog/$t"
done

# ---- 4. Debian rootfs via mmdebstrap --mode=unshare; SWARog built and tested inside ----
SHIM=$WORK/shim; mkdir -p "$SHIM"
TARFILTER=$(dirname "$MMDEBSTRAP")/tarfilter
if [ -f "$TARFILTER" ]; then ln -sfn "$TARFILTER" "$SHIM/mmtarfilter"; fi
export PATH=$SHIM:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
# The i386 sysroot: the packages of Debian 12, extracted only (no maintainer script runs).
BW_MIRROR=${MIRROR}
BW_SOURCES=("deb $BW_MIRROR bookworm main" "deb $SECURITY_MIRROR bookworm-security main")
[ -n "${SNAPSHOT:-}" ] || BW_SOURCES+=("deb $BW_MIRROR bookworm-updates main")
perl "$MMDEBSTRAP" --mode=unshare --variant=extract --architectures=i386 --keyring="$BW_KEYS_OUT" \
  --include="$SYSROOT_PKGS" --aptopt='Acquire::Languages "none"' \
  --extract-hook='ls "$1/var/cache/apt/archives" | grep "[.]deb$" > "$1/debs.txt"' \
  --extract-hook="download /debs.txt $OUT.sysroot-packages" \
  --extract-hook='rm "$1/debs.txt"' \
  bookworm "$STAGE/sysroot.tar" "${BW_SOURCES[@]}"
grep -q '^libc6-dev_.*_i386\.deb$' "$OUT.sysroot-packages" || { echo "the sysroot's package list is empty" >&2; exit 1; }
PKGS=bash,coreutils,tar,gzip,xz-utils,ca-certificates,git,build-essential,pkg-config,clang,lld,llvm,cmake
PKGS+=,clang-19,llvm-19-dev,python3
# 32-bit x86: the multilib parts of gcc 14, and clang's runtimes (profile-i386 for PGO).
PKGS+=,gcc-multilib,g++-multilib,libclang-rt-19-dev
# rustc compiles SWARog's bitcode helpers (plugins/swarog/docs/helpers.md). Debian 13's rustc uses the libllvm19
# package itself, so the bitcode comes from the plugin's own LLVM. Build-only: the hook below purges it.
BUILD_PKGS=rustc; [ "$SWAROG" = 1 ] || BUILD_PKGS=
[ -z "${EXTRA_PACKAGES:-}" ] || PKGS+=,$EXTRA_PACKAGES
CHROOT_PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
# Hook scripts run by mmdebstrap with the rootfs as $1 (inside the user namespace).
COMPILERS="gcc:g++ clang:clang++"; [ "$SWAROG" = 0 ] || COMPILERS+=" swarog"
cat > "$STAGE/hook-swarog.sh" <<HOOK
#!/bin/sh
set -eu
R=\$1
for p in clang-19 llvm-19-dev libllvm19; do
  v=\$(dpkg-query --admindir="\$R/var/lib/dpkg" -W -f '\${Version}' \$p)
  [ "\$v" = "$LLVM_PKG_VERSION" ] || { echo "\$p is \$v, expected $LLVM_PKG_VERSION" >&2; exit 1; }
done
# The sysroot: unpacked, links made relative (an absolute one would leave it), and the lib32 names that
# gcc -m32 and clang search pointed at Debian's i386 directories.
Y=\$R/usr/lib/koval/i686/sysroot
tar -xf "\$R/tmp/sysroot.tar" -C "\$Y" --exclude='./dev/*'
rm "\$R/tmp/sysroot.tar"
find "\$Y" -type l -lname '/*' ! -path "\$Y/dev/*" | while IFS= read -r l; do
  ln -sfn "\$(realpath -m -s --relative-to="\$(dirname "\$l")" "\$Y\$(readlink "\$l")")" "\$l"
done
ln -s lib/i386-linux-gnu "\$Y/usr/lib32"
ln -s lib/i386-linux-gnu "\$Y/lib32"
dangling=\$(find "\$Y/usr/include" "\$Y/usr/lib" "\$Y/lib" -xtype l)
[ -z "\$dangling" ] || { echo "dangling links in the sysroot: \$dangling" >&2; exit 1; }
[ -e "\$Y/usr/lib/i386-linux-gnu/libc.so.6" ] || [ -e "\$Y/lib/i386-linux-gnu/libc.so.6" ] || { echo "no libc in the sysroot" >&2; exit 1; }
mkdir -p "\$R/tmp/swb"
[ $SWAROG = 0 ] || tar -xf "\$R/tmp/swarog-src.tar" -C "\$R/tmp/swb"
tar -xf "\$R/tmp/fixture.tar" -C "\$R/tmp/swb"
chroot "\$R" env -i PATH=$CHROOT_PATH HOME=/tmp TMPDIR=/tmp sh -euc '
  cd /tmp/swb
  if [ $SWAROG = 1 ]; then
  cmake -S swarog -B build -DLLVM_DIR=/usr/lib/llvm-19/lib/cmake/llvm -DCMAKE_BUILD_TYPE=Release \
        -DSWAROG_HELPER_RUSTC=/usr/bin/rustc -DSWAROG_COMMIT=$COMMIT > cmake.log
  cmake --build build -j2 > build.log
  install -D -m 644 build/SWARogLower-llvm19.so /usr/lib/koval/swarog/SWARogLower-llvm19.so
  # the assembler: as/ is put first on PATH in a SWARog build, and named to clang by swarog-cc
  install -D -m 755 build/swarog-as /usr/lib/koval/swarog/bin/swarog-as
  install -m 755 swarog/asm/swarog-cc /usr/lib/koval/swarog/bin/swarog-cc
  mkdir -p /usr/lib/koval/swarog/as
  for n in as x86_64-linux-gnu-as; do ln -s ../bin/swarog-as /usr/lib/koval/swarog/as/\$n; done
  bash swarog/test/asm/image-smoke.sh /usr/lib/koval/swarog
  # smoke test: the AVX2 fixture kernel through the wrapper for Ivy Bridge, -O0 and -O2
  for o in O0 O2; do
    mkdir -p rep.\$o
    SWAROG_TARGET_CPU=ivybridge SWAROG_REPORT=/tmp/swb/rep.\$o /usr/lib/koval/swarog/bin/cc -\$o -mavx2 \
      -c fixture/core/server/tests/fixtures/c/cmake-avx2/src/kernel.c -o k.\$o.o
    /usr/lib/koval/swarog/bin/cc -\$o -mavx fixture/core/server/tests/fixtures/c/cmake-avx2/src/main.c k.\$o.o -o t.\$o
    bash swarog/tools/check-isa.sh k.\$o.o ivb > isa.\$o.txt
    grep -q "outside ivb: 0" isa.\$o.txt
    grep -q "llvm.x86.avx2.permd" rep.\$o/*.json
  done
  fi
  # 32-bit: the fixture with gcc, clang and the SWARog wrapper, -O0 and -O2; the results start with
  # the Debian 12 libraries of the sysroot and need nothing newer; SWARog lowers the AVX2 kernel
  Y=/usr/lib/koval/i686/sysroot
  F=fixture/core/server/tests/fixtures/c/i686-make
  export KOVAL_CC_FLAGS="-march=i686 -msse2 -mfpmath=sse -D_FILE_OFFSET_BITS=64"
  /usr/lib/koval/i686/bin/gcc -o gen32 \$F/gen.c
  ./gen32 > table.h
  mkdir -p rep32
  for c in $COMPILERS; do
    if [ \$c = swarog ]; then cc=/usr/lib/koval/i686/swarog/cc; cxx=/usr/lib/koval/i686/swarog/c++
    else cc=/usr/lib/koval/i686/bin/\${c%:*}; cxx=/usr/lib/koval/i686/bin/\${c#*:}; fi
    for o in O0 O2; do
      SWAROG_TARGET_CPU=pentium-m SWAROG_REPORT=/tmp/swb/rep32 \$cc -\$o -I. -o n32 \$F/main.c \$F/answer.s -lm
      SWAROG_TARGET_CPU=pentium-m SWAROG_REPORT=/tmp/swb/rep32 \$cxx -\$o -std=c++17 -pthread -o w32 \$F/words.cpp
      for p in n32 w32; do
        \$Y/lib/ld-linux.so.2 --library-path \$Y/lib/i386-linux-gnu:\$Y/usr/lib/i386-linux-gnu ./\$p > \$p.out
        objdump -T \$p | grep -o "GLIBC_[0-9.]*\|GLIBCXX_[0-9.]*" | sort -Vu > \$p.ver
        if grep -qx "GLIBC_2\.3[7-9]\|GLIBC_2\.[4-9][0-9]\|GLIBCXX_3\.4\.3[1-9]" \$p.ver; then echo "\$p needs more than Debian 12 has" >&2; exit 1; fi
      done
      grep -q "^ptr=4 off_t=8 time_t=4 sse2_math=1 answer=42 table=5050\$" n32.out
      grep -qx "caught sum=12 ptr=4" w32.out
      # every build of it computes the same floating-point result
      grep "^sum=" n32.out >> sums
    done
  done
  [ \$(sort -u sums | wc -l) = 1 ]
  [ $SWAROG = 1 ] || exit 0
  mkdir -p rep32k
  SWAROG_TARGET_CPU=pentium-m SWAROG_REPORT=/tmp/swb/rep32k /usr/lib/koval/i686/swarog/cc -O2 -mavx2 \
    -c fixture/core/server/tests/fixtures/c/cmake-avx2/src/kernel.c -o k32.o
  bash swarog/tools/check-isa.sh k32.o pentium-m > isa32.txt
  grep -q "outside pentium-m: 0" isa32.txt
  grep -q "llvm.x86.avx2.permd" rep32k/*.json
  if [ "$SWAROG_CTEST" = 1 ]; then
    ctest --test-dir build -E swarog-mutation --output-on-failure > ctest.log 2>&1 || { tail -300 ctest.log; exit 1; }
    tail -3 ctest.log
  fi
'
if [ $SWAROG = 0 ]; then rm -r "\$R/tmp/swb" "\$R/tmp/fixture.tar"; exit 0; fi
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
as_sha=\$(cat "\$R/usr/lib/koval/swarog/bin/swarog-as" "\$R/usr/lib/koval/swarog/bin/swarog-cc" | sha256sum | cut -d" " -f1)
smoke="cmake-avx2 kernel for ivybridge at -O0 and -O2: 0 instructions outside ivb (check-isa.sh); i686: gcc, clang and SWARog builds run on the Debian 12 sysroot, kernel for pentium-m clean"
[ "$SWAROG_CTEST" = 1 ] && smoke="\$smoke; ctest without SDE (no mutation test): \$(tail -3 "\$R/tmp/swb/ctest.log" | grep -o "[0-9]*% tests passed.*" || true)"
ver=\$(sed -n 's/^#define SWAROG_VERSION "\\(.*\\)"/\\1/p' "\$R/tmp/swb/swarog/lib/SWARogLower.cpp")
printf '{\n  "swarog_version": "%s",\n  "commit": "%s",\n  "source_sha256": "%s",\n  "source_tree": "%s",\n  "llvm_version": "%s",\n  "llvm_package": "%s",\n  "helper_compiler": "%s",\n  "plugin_path": "/usr/lib/koval/swarog/SWARogLower-llvm19.so",\n  "plugin_sha256": "%s",\n  "assembler_sha256": "%s",\n  "smoke_test": "%s"\n}\n' \
  "\$ver" "$COMMIT" "$SRC_SHA" "$SRC_TREE" "\$v" "$LLVM_PKG_VERSION" "\$helper" "\$sha" "\$as_sha" "\$smoke" > "\$R/etc/koval/swarog.json"
rm -r "\$R/tmp/swb" "\$R/tmp/swarog-src.tar" "\$R/tmp/fixture.tar"
HOOK
chmod 755 "$STAGE/hook-swarog.sh"

SOURCE_HOOK=(); [ "$SWAROG" = 0 ] || SOURCE_HOOK=("--customize-hook=upload $STAGE/swarog-src.tar /tmp/swarog-src.tar")
rm -f "$OUT.tar"
perl "$MMDEBSTRAP" --mode=unshare --variant=minbase --keyring="$KEYS_OUT" --include="$PKGS${BUILD_PKGS:+,$BUILD_PKGS}" \
  --aptopt='Acquire::Languages "none"' \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/doc/*' \
  --dpkgopt='path-include=/usr/share/doc/*/copyright' --dpkgopt='path-exclude=/usr/share/info/*' \
  --dpkgopt='path-exclude=/usr/share/locale/*' \
  --customize-hook="copy-in $STAGE/usr /" \
  --customize-hook='mkdir -p "$1/etc/koval"' \
  "${SOURCE_HOOK[@]}" \
  --customize-hook="upload $STAGE/fixture.tar /tmp/fixture.tar" \
  --customize-hook="upload $STAGE/sysroot.tar /tmp/sysroot.tar" \
  --customize-hook="$STAGE/hook-swarog.sh \"\$1\"" \
  --customize-hook='dpkg-query --admindir="$1/var/lib/dpkg" -W > "$1/etc/koval/packages.txt"' \
  "trixie" "$OUT.tar" \
  "deb $MIRROR trixie main" "deb $MIRROR trixie-updates main" "deb $SECURITY_MIRROR trixie-security main"

tar -xOf "$OUT.tar" ./etc/koval/packages.txt > "$OUT.packages"
if [ "$SWAROG" = 1 ]; then
  tar -xOf "$OUT.tar" ./etc/koval/swarog.json > "$OUT.swarog.json"
  cat "$OUT.swarog.json"
fi
rm -f "$STAGE/sysroot.tar"

# ---- 5. squashfs (zstd); SOURCE_DATE_EPOCH (exported above) normalises all file and fs times ----
mksquashfs - "$OUT.squashfs" -tar -comp zstd -Xcompression-level 15 -processors 2 \
  -root-uid 0 -root-gid 0 -root-mode 755 -noappend < "$OUT.tar" >/dev/null
rm -f "$OUT.tar"
sha256sum "$OUT.squashfs" | tee "$OUT.sha256"
echo "built $OUT.squashfs"
