#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# SWARog Rust intrinsic matrix, for ONE LLVM major (the Rust toolchain's LLVM, opt/llc/clang and the
# plugin must all be the same major).
#
# Required env:
#   SDE                path to sde64 (Intel SDE)
#   WORK               scratch directory (generated sources, bitcode, binaries)
#   SWAROG_PLUGIN      SWARogLower.so built against LLVM $LLVM_MAJOR   (build with build-plugin.sh)
#   RUST_LLVM_HOME     RUSTUP_HOME of a Rust toolchain whose `rustc -vV` LLVM major == $LLVM_MAJOR
#   RUST_TOOLCHAIN     toolchain name in that RUSTUP_HOME (e.g. 1.81.0-x86_64-unknown-linux-gnu)
# Optional env:
#   LLVM_MAJOR (18)  LLVM_BIN (/usr/lib/llvm-$LLVM_MAJOR/bin; dir with opt llc clang llvm-extract llvm-nm)
#   TARGETS (core2,x86-64,ivybridge,haswell,pentium-m)   UNITS (regex on unit names)   JOBS (2, max 2)
#   GATE_CMD  command that must exit 0 before each heavy step (it is polled every 60 s, or GATE_SLEEP)
#   STEPS ("gen matrix report")   FRESH=1 ignore previous results   SKIP_I686=1
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
: "${SDE:?}" "${WORK:?}" "${SWAROG_PLUGIN:?}" "${RUST_LLVM_HOME:?}" "${RUST_TOOLCHAIN:?}"
export LLVM_MAJOR=${LLVM_MAJOR:-18}
export LLVM_BIN=${LLVM_BIN:-/usr/lib/llvm-$LLVM_MAJOR/bin}
export TMPDIR=${TMPDIR:-$WORK/tmp}; mkdir -p "$TMPDIR" "$WORK"
export RUSTUP_HOME=$RUST_LLVM_HOME
TCDIR=$RUSTUP_HOME/toolchains/$RUST_TOOLCHAIN
export RUSTC=$TCDIR/bin/rustc
export WORK SDE
STD=$TCDIR/lib/rustlib/src/rust/library/stdarch/crates/core_arch/src
RLLVM=$($RUSTC -vV | sed -n 's/^LLVM version: \([0-9]*\).*/\1/p')
[ "$RLLVM" = "$LLVM_MAJOR" ] || { echo "rustc LLVM $RLLVM != LLVM_MAJOR $LLVM_MAJOR" >&2; exit 2; }
export GEN_X64=$WORK/gen/$RUST_TOOLCHAIN/x86_64 GEN_I686=$WORK/gen/$RUST_TOOLCHAIN/i686
export OUT=${OUT:-$HERE/results}
export GATE_CMD=${GATE_CMD:-}
STEPS=${STEPS:-"gen matrix report"}
for s in $STEPS; do case $s in
  gen)
    [ -f "$GEN_X64/manifest.tsv" ] || python3 -I "$HERE/gen.py" --stdarch "$STD" --out "$GEN_X64" --arch x86_64
    if [ -z "${SKIP_I686:-}" ] && [ ! -f "$GEN_I686/manifest.tsv" ]; then
      python3 -I "$HERE/gen.py" --stdarch "$STD" --out "$GEN_I686" --arch i686; fi ;;
  matrix) python3 -I "$HERE/matrix.py" ;;
  report) python3 -I "$HERE/report.py" "$OUT" ;;
esac; done
