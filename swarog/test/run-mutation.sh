#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutation checks: prove that the test gates can fail.
#  1. keep +sse4.1/+popcnt (hidden pass option) -> the ISA check must FAIL
#  2. drop the RDRAND classification rule       -> the negative test's message regex must FAIL
# Each mutation first runs the unmutated control (must pass).
# Env: PLUGIN, CLANG (clang-18), OPT (opt-18), LLC (llc-18), WORK
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
PLUGIN=${PLUGIN:-$ROOT/build/SWARogLower.so}
CLANG=${CLANG:-clang-18}; OPT=${OPT:-opt-18}; LLC=${LLC:-llc-18}
export TMPDIR=${TMPDIR:-/vectorlegis_ssd_pool/KOVAL-scratch/tmp}
WORK=${WORK:-$TMPDIR/swarog-mutation-work}
mkdir -p "$WORK"; cd "$WORK" || exit 2
fail=0
ALLF="-msse4.2 -mbmi -mbmi2 -mavx2 -mfma -maes -mpopcnt -mlzcnt -mmovbe -mpclmul -mf16c"
$CLANG -O2 $ALLF -S -emit-llvm "$HERE/feat_strip.c" -o fs.ll

lower() { # extra opt flags...
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" fs.ll -o fs.bc 2> /dev/null &&
  $LLC -mcpu=core2 -filetype=obj fs.bc -o fs.o
}
echo "== mutation 1: leave +popcnt and +sse4.1 in the function attributes"
lower && "$ROOT/tools/check-isa.sh" fs.o core2 > /dev/null && echo "control: clean (ok)" || { echo "control FAILED"; fail=1; }
for f in popcnt sse4.1; do
  lower -swarog-debug-keep-feature=$f
  if "$ROOT/tools/check-isa.sh" fs.o core2 > m1.txt; then echo "MUTATION NOT DETECTED ($f)"; fail=1
  else echo "detected ($f kept): $(head -1 m1.txt)"; fi
done

echo "== mutation 2: remove the RDRAND hard-error rule"
$CLANG -O2 -mrdrnd -mrdseed -S -emit-llvm "$HERE/neg_rdrand_only.c" -o rd.ll 2>/dev/null || {
  printf '#include <immintrin.h>\nunsigned f(unsigned *o){return _rdrand32_step(o);}\n' > neg_rdrand_only.c
  $CLANG -O2 -mrdrnd -S -emit-llvm neg_rdrand_only.c -o rd.ll; }
RX='cannot lower llvm.x86.rdrand.32 in function .*hardware entropy'
SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower rd.ll -disable-output 2> rd.err
grep -q -E "$RX" rd.err && echo "control: message present (ok)" || { echo "control FAILED"; fail=1; }
SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-debug-drop-rule=rdrand rd.ll -disable-output 2> rd2.err
if grep -q -E "$RX" rd2.err; then echo "MUTATION NOT DETECTED"; fail=1
else echo "detected: $(head -1 rd2.err)"; fi
[ $fail -eq 0 ] && echo "mutation checks: all detected" || echo "mutation checks: FAILED"
exit $fail
