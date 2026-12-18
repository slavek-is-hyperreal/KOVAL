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
export TMPDIR=${TMPDIR:-$ROOT/build/tmp}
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

# ---- stage 2 mutations -------------------------------------------------------
# The oracle is the native SSE4.2 instruction; the lowered core2 build must match it
# (control) and must NOT match when the lowering is deliberately broken.
HAVE42=0; grep -q sse4_2 /proc/cpuinfo 2>/dev/null && HAVE42=1
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then runo() { prlimit --core=0 "$SDE" -nhm -- "$@"; }
elif [ $HAVE42 = 1 ]; then runo() { prlimit --core=0 "$@"; }
else runo() { return 99; }; fi
CHK=0
if { [ -n "${SDE:-}" ] && [ -x "$SDE" ]; } || [ $HAVE42 = 1 ]; then CHK=1; fi
mutate_equiv() { # name src hidden-opt...
  local name=$1 src=$2; shift 2
  $CLANG -O2 -msse4.2 -S -emit-llvm "$HERE/$src" -o "$name.ll" || return 2
  $CLANG -O2 -msse4.2 "$HERE/$src" -o "$name.oracle" -lm || return 2
  runo ./"$name.oracle" > "$name.oracle.out" 2>/dev/null || return 2
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" "$name.ll" -o "$name.bc" 2> /dev/null &&
  $CLANG -O2 "$name.bc" -o "$name.bin" -lm 2> /dev/null || return 2
  runo ./"$name.bin" > "$name.out" 2>/dev/null
  cmp -s "$name.oracle.out" "$name.out"
}
if [ $CHK = 1 ]; then
  echo "== mutation 3: wrong CRC32C polynomial"
  if mutate_equiv crcm sse42_crc32_equiv.c; then echo "control: lowered crc32 equals the oracle (ok)"; else echo "control FAILED"; fail=1; fi
  if mutate_equiv crcm sse42_crc32_equiv.c -swarog-debug-crc-poly=0xEDB88320; then echo "MUTATION NOT DETECTED (zlib polynomial)"; fail=1
  else echo "detected: zlib polynomial 0xEDB88320 differs from the crc32 instruction ($(diff crcm.oracle.out crcm.out | grep -c '^<') test lines differ)"; fi
  if mutate_equiv crcm sse42_crc32_equiv.c -swarog-debug-crc-poly=0x82F63B79; then echo "MUTATION NOT DETECTED (one bit)"; fail=1
  else echo "detected: one-bit polynomial change"; fi
  echo "== mutation 4: pcmpistri/pcmpestri aggregation mode broken"
  if mutate_equiv pcm sse42_pcmpstr_equiv.c; then echo "control: lowered pcmpstr equals the oracle (ok)"; else echo "control FAILED"; fail=1; fi
  for agg in 0 1 2 3; do
    if mutate_equiv pcm sse42_pcmpstr_equiv.c -swarog-debug-break-agg=$agg; then echo "MUTATION NOT DETECTED (aggregation $agg)"; fail=1
    else
      # only the imm values with that aggregation (imm[3:2] == agg) may differ
      bad=$(diff pcm.oracle.out pcm.out | grep '^<' | awk '{print $2}' | sed 's/pcmpstr_imm_//' | while read h; do echo $(( (0x$h >> 2) & 3 )); done | sort -u | tr '\n' ' ')
      echo "detected: aggregation $agg broken; differing modes have imm[3:2] in { $bad}"
      [ "$bad" = "$agg " ] || { echo "UNEXPECTED set of differing modes"; fail=1; }
    fi
  done
else echo "== mutations 3/4 SKIPPED (no SSE4.2 oracle: set SDE or run on an SSE4.2 host)"; fi

echo "== mutation 5: negated features (-sse) dropped by the rewrite"
# unoptimized IR, so the vectorizer runs AFTER the pass and sees the rewritten attributes
$CLANG -O2 -Xclang -disable-llvm-passes -ffreestanding -mno-sse -S -emit-llvm "$HERE/feat_nosse.c" -o ns.ll
nosse_obj() { SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,default<O2>' "$@" ns.ll -o ns.bc 2> /dev/null && $LLC -mcpu=core2 -filetype=obj ns.bc -o ns.o; }
nosse_obj && ! objdump -d ns.o | grep -q xmm && echo "control: no xmm (ok)" || { echo "control FAILED"; fail=1; }
nosse_obj -swarog-debug-drop-negations
if ! objdump -d ns.o | grep -q xmm; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected: dropped -sse lets the backend use xmm"; fi
echo "== mutation 6: retpoline / SLS features dropped by the rewrite"
$CLANG -O2 -msse4.2 -mretpoline -mharden-sls=all -S -emit-llvm "$HERE/feat_mode.c" -o fm.ll
lower_fm() { SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" fm.ll -o fm.bc 2> /dev/null && $LLC -mcpu=core2 -filetype=obj fm.bc -o fm.o; }
lower_fm && objdump -dr fm.o | grep -q __llvm_retpoline && echo "control: retpoline thunk calls present (ok)" || { echo "control FAILED"; fail=1; }
lower_fm -swarog-debug-drop-mode-features
if objdump -dr fm.o | grep -q __llvm_retpoline; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected: raw indirect calls without the retpoline feature"; fi
echo "== mutation 7: a dead lowering-table key"
printf 'swarog-table: sse42.crc32.32.8\nswarog-table: fma.vfmadd.ps\n' > tk.txt
printf 'x86_sse42_crc32_32_8\n' > td.txt
if "$HERE/check-table-keys.sh" td.txt tk.txt > tk.out; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected: $(head -1 tk.out)"; fi
[ $fail -eq 0 ] && echo "mutation checks: all detected" || echo "mutation checks: FAILED"
exit $fail
