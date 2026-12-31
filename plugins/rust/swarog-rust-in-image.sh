#!/bin/bash
# Runs inside the Rust guest image while build-rust-image.sh builds it: compiles the SWARog plugin against
# the LLVM sources of the image's rustc, compiles the RUSTC_WRAPPER, and tests both with the real cargo.
# swarog-as, the assembler for the .s and .S files of build scripts, is built against Debian's LLVM 19
# (rustc's LLVM is not installed as a library to link with); it does not touch what rustc compiles.
# Any failure (the plugin does not load, does not lower, or changes a result) fails the image build.
# Inputs: /tmp/sw/{swarog-src,fixture,llvm-src}.tar and the variables checked below.
set -euo pipefail
: "$COMMIT" "$SOURCE_SHA256" "$SOURCE_TREE" "$RUSTC_COMMIT" "$RUSTC_SRC_SHA256" "$LLVM_VERSION" "$LLVM_SUFFIX"
. /etc/profile.d/koval-rust.sh
cd /tmp/sw
for t in swarog-src fixture llvm-src; do tar -xf $t.tar; done
D=/usr/lib/koval/swarog
PLUGIN=$D/SWARogLower-rustc.so
WRAPPER=$D/bin/swarog-rustc
ASSEMBLER=$D/bin/swarog-as
RUSTC=$(command -v rustc)
die() { echo "swarog image build: $*" >&2; exit 1; }
quiet() { "$@" > step.log 2>&1 || { tail -60 step.log >&2; die "failed: $*"; }; }

# ---- 1. LLVM headers of exactly this rustc (configured headers and the generated intrinsics; no LLVM library) ----
# Assertions off as in the released rustc: it decides LLVM_ENABLE_ABI_BREAKING_CHECKS, i.e. class layouts.
quiet cmake -S llvm-project/llvm -B llvm-build -DCMAKE_BUILD_TYPE=Release -DLLVM_TARGETS_TO_BUILD=X86 \
  -DLLVM_VERSION_SUFFIX="$LLVM_SUFFIX" -DLLVM_ENABLE_ASSERTIONS=OFF -DLLVM_INCLUDE_TESTS=OFF \
  -DLLVM_INCLUDE_BENCHMARKS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_INCLUDE_DOCS=OFF \
  -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_LIBXML2=OFF
grep -qx "#define LLVM_VERSION_STRING \"$LLVM_VERSION$LLVM_SUFFIX\"" llvm-build/include/llvm/Config/llvm-config.h \
  || die "the LLVM sources are not version $LLVM_VERSION"
quiet cmake --build llvm-build -j2 --target intrinsics_gen target_parser_gen analysis_gen vt_gen
LIBLLVM=$(echo "$(dirname "$(dirname "$RUSTC")")"/lib/libLLVM.so.*"$LLVM_SUFFIX")
[ -f "$LIBLLVM" ] || die "rustc's libLLVM not found"
nm -D "$LIBLLVM" > llvm-syms.txt
grep -q "DisableABIBreakingChecksE" llvm-syms.txt || die "rustc's LLVM was built with ABI-breaking checks"

# ---- 2. plugin and wrapper ----
quiet cmake -S swarog -B build -DLLVM_DIR=/tmp/sw/llvm-build/lib/cmake/llvm -DCMAKE_BUILD_TYPE=Release \
  -DSWAROG_HELPER_RUSTC="$RUSTC" -DSWAROG_COMMIT="$COMMIT"
quiet cmake --build build -j2 --target SWARogLower
mkdir -p $D/bin
install -m 644 "build/SWARogLower-llvm${LLVM_VERSION%%.*}.so" $PLUGIN
# The plugin must use the LLVM already in the rustc process, never bring a second one.
readelf -d $PLUGIN > needed.txt
! grep NEEDED needed.txt | grep -qi llvm || die "the plugin links an LLVM library"
# Lazy binding would hide a missing LLVM symbol until a lowering calls it.
nm -D --defined-only "$LIBLLVM" | awk '{ sub(/@.*/, "", $NF); print $NF }' | sort -u > llvm-defined.txt
nm -D --undefined-only $PLUGIN | awk '$1 == "U" && $2 ~ /4llvm|^LLVM/ { sub(/@.*/, "", $2); print $2 }' | sort -u > plugin-needs.txt
[ -s plugin-needs.txt ] || die "no LLVM symbol in the plugin"
comm -23 plugin-needs.txt llvm-defined.txt > missing.txt
[ ! -s missing.txt ] || { c++filt < missing.txt >&2; die "rustc's LLVM does not export these symbols of the plugin"; }
quiet rustc --edition 2021 --test swarog/rustc-wrapper/src/main.rs -o wrapper-tests
quiet ./wrapper-tests
export KOVAL_IMAGE_RUSTC=$RUSTC KOVAL_IMAGE_PLUGIN=$PLUGIN KOVAL_IMAGE_AS=$ASSEMBLER
quiet rustc --edition 2021 --crate-name swarog_rustc -O -C strip=symbols --remap-path-prefix=/tmp/sw=. swarog/rustc-wrapper/src/main.rs -o $WRAPPER
unset KOVAL_IMAGE_RUSTC KOVAL_IMAGE_PLUGIN KOVAL_IMAGE_AS
chmod 755 $WRAPPER
# --- the assembler
quiet cmake -S swarog -B build-as -DLLVM_DIR=/usr/lib/llvm-19/lib/cmake/llvm -DCMAKE_BUILD_TYPE=Release \
  -DSWAROG_HELPER_RUSTC="$RUSTC" -DSWAROG_COMMIT="$COMMIT"
quiet cmake --build build-as -j2 --target swarog-as
install -m 755 build-as/swarog-as $ASSEMBLER
# as/ is first on PATH in a SWARog build. The wrapper under this name reads the settings from the control
# disk and starts swarog-as. A copy, not a link: its name says what it is, also after realpath.
mkdir -p $D/as
install -m 755 $WRAPPER $D/as/as
ln -s as $D/as/x86_64-linux-gnu-as
# --- end of the assembler

# ---- 3. smoke test: the avx2-demo fixture for an Ivy Bridge, the way guest-build-rust.sh runs it ----
T=x86_64-unknown-linux-gnu
IVB=+aes,+avx,+crc32,+f16c,+fsgsbase,+pclmul,+popcnt,+rdrnd,+sse3,+sse4.1,+sse4.2,+ssse3,+xsave,+xsaveopt
mkdir -p /run/ctl /run/in/swarog-report
printf 'KOVAL_SWAROG=1\0SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=%s\0' $IVB > /run/ctl/env
export CARGO_HOME=/tmp/sw/cargo-home CARGO_INCREMENTAL=0
swcargo() { RUSTC=$RUSTC RUSTC_WRAPPER=$WRAPPER RUSTC_WORKSPACE_WRAPPER='' cargo "$@"; }
for o in 0 3; do
  B="build --manifest-path fixture/Cargo.toml --release --offline --locked --target $T -j2 --config profile.release.opt-level=$o"
  # Without SWARog the binary must contain AVX2, or the checks below prove nothing.
  # shellcheck disable=SC2086
  quiet cargo $B --target-dir plain$o
  rc=0; bash swarog/tools/check-isa.sh plain$o/$T/release/avx2-demo ivb > isa-plain$o.txt || rc=$?
  [ $rc = 1 ] || die "the fixture has no AVX2 at opt-level $o, or was not checked (check-isa.sh exit $rc)"
  # shellcheck disable=SC2086
  swcargo $B --target-dir sw$o > step.log 2>&1 || { tail -60 step.log >&2; die "the SWARog build failed at opt-level $o"; }
  bash swarog/tools/check-isa.sh sw$o/$T/release/avx2-demo ivb > isa$o.txt || { cat isa$o.txt >&2; die "instructions outside Ivy Bridge at opt-level $o"; }
  grep -q "outside ivb: 0" isa$o.txt || die "check-isa.sh gave no verdict"
  sw$o/$T/release/avx2-demo > run$o.txt || { cat run$o.txt >&2; die "wrong result at opt-level $o"; }
  grep -q " match$" run$o.txt || die "wrong result at opt-level $o"
  mkdir rep$o
  mv /run/in/swarog-report/*.json rep$o/ || die "no reports: the plugin was not loaded"
  for i in avx2.permd avx2.pshuf.b; do
    grep -Eq "\"llvm.x86.$i\",\"action\":\"lowered\"" rep$o/*.json || die "llvm.x86.$i was not lowered at opt-level $o"
  done
done
# f64 FMA: the lowering links a bitcode helper into the crate. 1 + 2^-27 squared, minus 1 + 2^-26, is
# 2^-54 with one rounding and 0 with two. (f64::mul_add would not do: std compiles it as a function without
# the fma feature, which the pass leaves alone, and libm computes it.)
cat > fma.rs <<'RS'
use std::arch::x86_64::*;
#[target_feature(enable = "fma")]
#[inline(never)]
unsafe fn fma(a: f64, b: f64, c: f64) -> f64 { _mm_cvtsd_f64(_mm_fmadd_sd(_mm_set_sd(a), _mm_set_sd(b), _mm_set_sd(c))) }
fn main() {
    let a = std::hint::black_box(f64::from_bits(0x3FF0_0000_0200_0000));
    let r = unsafe { fma(a, a, -f64::from_bits(0x3FF0_0000_0400_0000)) };
    println!("{:016x}", r.to_bits());
}
RS
for o in 0 3; do
  quiet rustc --edition 2021 --crate-name fma --target $T -C opt-level=$o fma.rs -o fma-plain$o
  rc=0; bash swarog/tools/check-isa.sh fma-plain$o ivb > isa-fma-plain.txt || rc=$?
  [ $rc = 1 ] || die "the FMA test has no FMA instruction at opt-level $o, or was not checked (check-isa.sh exit $rc)"
  quiet $WRAPPER "$RUSTC" --edition 2021 --crate-name fma --crate-type bin --emit=link --target $T -C opt-level=$o fma.rs -o fma$o
  bash swarog/tools/check-isa.sh fma$o ivb > isa-fma.txt || { cat isa-fma.txt >&2; die "FMA: instructions outside Ivy Bridge at opt-level $o"; }
  [ "$(./fma$o)" = 3c90000000000000 ] || die "FMA: wrong result at opt-level $o"
  mkdir repf$o
  mv /run/in/swarog-report/*.json repf$o/ || die "FMA: no report"
  grep -Eq '"llvm.fma.f64","action":"lowered"' repf$o/*.json || die "llvm.fma.f64 was not lowered at opt-level $o"
done
# --- assembly: gcc and as by name, 64-bit and 32-bit; the environment must not change the settings
SWAROG_TARGET_FEATURES=+avx,+bmi2,+movbe SWAROG_AS=/bin/false SWAROG_AS_IDENTITY=1 SWAROG_REPORT=/nowhere \
  bash swarog/test/asm/image-smoke.sh $D /run/in/swarog-report || die "swarog-as does not work"
mkdir repa
mv /run/in/swarog-report/asm-*.json repa/ || die "no reports: swarog-as was not used"
# --- end of assembly
# The compiler must stay stable: #![feature] is refused with the plugin (E0725) and without it (E0554).
printf '#![feature(core_intrinsics)]\n#![allow(internal_features)]\npub fn f() {}\n' > feat.rs
for t in "--target $T:E0725" ":E0554"; do
  # shellcheck disable=SC2086
  if $WRAPPER "$RUSTC" --crate-name feat --crate-type lib --emit=link ${t%:*} feat.rs -o feat.rlib 2> feat.txt; then die "a nightly feature was accepted (${t#*:})"; fi
  grep -q "${t#*:}" feat.txt || { cat feat.txt >&2; die "expected ${t#*:}"; }
done
! $WRAPPER /usr/bin/true -vV 2> other.txt || die "the wrapper ran another compiler"
rm -r /run/ctl /run/in

# ---- 4. manifest, read by the server from the image ----
VER=$(sed -n 's/^#define SWAROG_VERSION "\(.*\)"/\1/p' swarog/lib/SWARogLower.cpp)
[ -n "$VER" ] || die "no SWAROG_VERSION"
mkdir -p /etc/koval
cat > /etc/koval/swarog.json <<JSON
{
  "swarog_version": "$VER",
  "commit": "$COMMIT",
  "source_sha256": "$SOURCE_SHA256",
  "source_tree": "$SOURCE_TREE",
  "llvm_version": "$LLVM_VERSION",
  "llvm_source": "src/llvm-project of rustc $RUSTC_COMMIT",
  "llvm_source_tarball_sha256": "$RUSTC_SRC_SHA256",
  "helper_compiler": "$(sed -n 's/^const char HelperCompiler\[\] = "\(.*\)";/\1/p' build/generated/SWARogHelpers.inc)",
  "plugin_path": "$PLUGIN",
  "plugin_sha256": "$(sha256sum $PLUGIN | cut -d' ' -f1)",
  "wrapper_path": "$WRAPPER",
  "wrapper_sha256": "$(sha256sum $WRAPPER | cut -d' ' -f1)",
  "assembler_sha256": "$(cat $ASSEMBLER $D/as/as | sha256sum | cut -d' ' -f1)",
  "rustc_unstable_flags": "-Z llvm-plugins, -Z allow-features= (RUSTC_BOOTSTRAP=<crate name>, target crates only)",
  "smoke_test": "avx2-demo for Ivy Bridge at opt-level 0 and 3: 0 instructions outside ivb (check-isa.sh), result equal to scalar; f64 FMA through the bitcode helper: exact; swarog-as: gcc and as by name, 64-bit and 32-bit; #![feature] refused"
}
JSON

# ---- 5. the build-only packages go, with what came for them: a crate must not find their libraries ----
export DEBIAN_FRONTEND=noninteractive
quiet apt-get -y -o APT::Sandbox::User=root purge --auto-remove llvm-19-dev
grep '^Removing ' step.log
dpkg --audit > audit.txt
[ ! -s audit.txt ] || { cat audit.txt >&2; die "packages are broken after the purge"; }
[ ! -e /usr/lib/llvm-19/include ] || die "LLVM's development files are still in the image"
$ASSEMBLER --swarog-rules | grep -q shlx || die "swarog-as does not start without them"
