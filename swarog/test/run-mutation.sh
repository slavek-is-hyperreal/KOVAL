#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutation checks: prove that the test gates can fail.
#  1. keep +sse4.1/+popcnt (hidden pass option) -> the ISA check must FAIL
#  2. drop the RDRAND rule                      -> the negative test's message regex must FAIL
#  ...
#  36-41. rounding and half conversions
#  50-53. f32 FMA fast path, permd/permps on AVX
#  70, 71. pshufb and vpermd without a data-dependent address
#  90-92. vpternlog and the AVX-512 shifts by an immediate
#  31, 32. change a rule file, build a plugin from it -> the existing tests must FAIL
#  33. the plugin of 31 against the committed support matrix -> the matrix check must FAIL
#  60-62. the loop-free clmul helper (hole mask, high-half reversal, Karatsuba)
#  27, 34, 35. change the bitcode helpers or how they are linked -> the fp and helpers tests must FAIL
# Each mutation first runs the unmutated control (must pass).
# Env: LLVM_BIN / PLUGIN / CLANG / OPT / LLC (see llvm-env.sh), WORK
# No core dumps, inherited by everything below: 0 does not stop a piped core handler, 1 does. Where the
# hard limit is already 0 (a container) it cannot be raised, and that is fine.
prlimit --pid $$ --core=1:1 2> /dev/null || true
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
. "$HERE/llvm-env.sh"
llvm_env_check || exit 2
export TMPDIR=${TMPDIR:-$ROOT/build/tmp}
WORK=${WORK:-$TMPDIR/swarog-mutation-work}
mkdir -p "$WORK"; cd "$WORK" || exit 2
fail=0
ALLF="-msse4.2 -mbmi -mbmi2 -mavx2 -mfma -maes -mpopcnt -mlzcnt -mmovbe -mpclmul -mf16c"
$CLANG -O2 $ALLF -S -emit-llvm "$HERE/feat_strip.c" -o fs.ll

# ---- plugins built from a changed copy of rules/ or helpers/src ------------------------------------
# build_mutant <name> <file> <sed expression>: sets MUTANT to the plugin
build_mutant() {
  local d=$WORK/$1 v=SWAROG_RULES_DIR; [ "$(dirname "$2")" = helpers/src ] && v=SWAROG_HELPERS_DIR
  mkdir -p "$d/src"; cp "$ROOT/$(dirname "$2")"/* "$d/src/"
  sed -i "$3" "$d/src/$(basename "$2")"
  if cmp -s "$ROOT/$2" "$d/src/$(basename "$2")"; then echo "the mutation did not change $2"; fail=1; return 1; fi
  if ! cmake -S "$ROOT" -B "$d/build" -DLLVM_DIR="$("$LLVM_CONFIG" --cmakedir)" ${RUSTC:+-DSWAROG_HELPER_RUSTC="$RUSTC"} "-D$v=$d/src" > "$d/build.log" 2>&1 ||
     ! cmake --build "$d/build" >> "$d/build.log" 2>&1; then echo "mutant build FAILED"; tail -5 "$d/build.log"; fail=1; return 1; fi
  MUTANT=$d/build/SWARogLower-llvm$LLVM_MAJOR.so
}

lower() { # extra opt flags...
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" fs.ll -o fs.bc 2> /dev/null &&
  $LLC -mcpu=core2 -filetype=obj fs.bc -o fs.o
}
echo "== mutation 1: leave +popcnt and +sse4.1 in the function attributes"
lower && "$ROOT/tools/check-isa.sh" fs.o core2 > /dev/null && echo "control: clean (ok)" || { echo "control FAILED"; fail=1; }
for f in popcnt sse4.1; do
  lower -swarog-debug-keep-feature=$f
  "$ROOT/tools/check-isa.sh" fs.o core2 > m1.txt; rc=$?
  case $rc in # only 1 is a finding; 2 is "not checked"
    0) echo "MUTATION NOT DETECTED ($f)"; fail=1 ;;
    1) echo "detected ($f kept): $(head -1 m1.txt)" ;;
    *) echo "control FAILED: check-isa exit $rc ($f)"; fail=1 ;;
  esac
done

echo "== mutation 2: remove the RDRAND rule (freestanding code must get its error)"
$CLANG -O2 -ffreestanding -mrdrnd -mrdseed -S -emit-llvm "$HERE/neg_rdrand_only.c" -o rd.ll 2>/dev/null || {
  printf '#include <immintrin.h>\nunsigned f(unsigned *o){return _rdrand32_step(o);}\n' > neg_rdrand_only.c
  $CLANG -O2 -ffreestanding -mrdrnd -S -emit-llvm neg_rdrand_only.c -o rd.ll; }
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
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then runo() { "$SDE" -nhm -- "$@"; }
elif [ $HAVE42 = 1 ]; then runo() { "$@"; }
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
# ---- stage 3 mutations (BMI / TBM) ---------------------------------------------------
# Oracle: native BMI on SDE Haswell (TBM: the reference build, see tbm_equiv.c). The lowered build
# is core2 code run under SDE Merom. Needs SDE (the host has no BMI).
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then
  BF="-mbmi -mbmi2 -mlzcnt -mpopcnt -mmovbe -madx -Wno-unused-function"
  # mutate_bmi <name> <src> <width> <oracle-extra-flags> <rung-extra-flags> [opt flags...]
  # prints the names of the test lines that differ from the oracle; returns 0 if none differ
  mutate_bmi() {
    local name=$1 src=$2 bw=$3 ofe=$4 rfe=$5; shift 5
    if [ ! -s "$name.oracle.out" ]; then
      $CLANG -O2 $BF $ofe -DBW=$bw "$HERE/$src" -o "$name.oracle" -lm || return 2
      "$SDE" -hsw -- ./"$name.oracle" > "$name.oracle.out" 2>/dev/null || return 2
    fi
    $CLANG -O2 $BF $rfe -DBW=$bw -S -emit-llvm "$HERE/$src" -o "$name.ll" || return 2
    SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" "$name.ll" -o "$name.bc" 2> /dev/null &&
    $CLANG -O2 "$name.bc" -o "$name.bin" -lm 2> /dev/null || return 2
    "$SDE" -mrm -- ./"$name.bin" > "$name.out" 2>/dev/null
    DIFFS=$(diff "$name.oracle.out" "$name.out" | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -z "$DIFFS" ] && cmp -s "$name.oracle.out" "$name.out"
  }
  # expect_mut <label> <allowed-regex> <name> <src> <width> <ofe> <rfe> <opt flags...>
  expect_mut() {
    local label=$1 rx=$2; shift 2
    if mutate_bmi "$@"; then echo "MUTATION NOT DETECTED ($label)"; fail=1; return; fi
    if [ -z "$DIFFS" ]; then echo "mutation run failed to build/run ($label)"; fail=1; return; fi
    local d bad=0
    for d in $DIFFS; do echo "$d" | grep -q -E "$rx" || bad=1; done
    if [ $bad = 1 ]; then echo "UNEXPECTED set of differing tests ($label): $DIFFS"; fail=1
    else echo "detected ($label): differing tests: $DIFFS"; fi
  }
  TBMO="-DTBM_ORACLE -mno-tbm"
  # LLVM's own InstCombine folds bextri with a constant control into shifts, so for TBM the IR is
  # taken before any optimization (the pass sees the intrinsic, as it does in the real pipeline)
  TBMR="-mtbm -Xclang -disable-llvm-passes"
  echo "== mutation 8: BEXTR length clamp off by one (len == width-1 treated as >= width)"
  for w in 32 64; do
    if mutate_bmi bm$w bmi_equiv.c $w "" ""; then echo "control $w: lowered BMI equals the oracle (ok)"; else echo "control $w FAILED: $DIFFS"; fail=1; fi
    expect_mut "bextr $w" '^bextr_' bm$w bmi_equiv.c $w "" "" -swarog-debug-bmi-mutation=1
  done
  if mutate_bmi tb32 tbm_equiv.c 32 "$TBMO" "$TBMR"; then echo "control: lowered TBM equals the reference (ok)"; else echo "control FAILED: $DIFFS"; fail=1; fi
  expect_mut "bextri (TBM) 32" '^(bextri32|ref_matches)' tb32 tbm_equiv.c 32 "$TBMO" "$TBMR" -swarog-debug-bmi-mutation=1
  echo "== mutation 9: BZHI index >= width returns 0 instead of the source"
  for w in 32 64; do expect_mut "bzhi $w" '^bzhi_' bm$w bmi_equiv.c $w "" "" -swarog-debug-bmi-mutation=2; done
  echo "== mutation 10: PDEP consumes the source bits MSB first (bit-order error)"
  for w in 32 64; do expect_mut "pdep order $w" '^(pdep_|pdep_pext)' bm$w bmi_equiv.c $w "" "" -swarog-debug-bmi-mutation=3; done
  echo "== mutation 11: unrolled constant-mask PDEP/PEXT shift off by one"
  for w in 32 64; do expect_mut "const-mask $w" '^(pdep_const|pext_const)$' bm$w bmi_equiv.c $w "" "" -swarog-debug-bmi-mutation=4; done
  echo "== mutation 12: PEXT result bit position off by one (loop)"
  for w in 32 64; do expect_mut "pext position $w" '^(pext_|pdep_pext)' bm$w bmi_equiv.c $w "" "" -swarog-debug-bmi-mutation=5; done
else echo "== mutations 8-12 SKIPPED (no SDE: BMI oracle needs it)"; fi

# ---- stage 4 mutations (crypto) ------------------------------------------------------
# Oracle: the native instructions on an SDE chip (AES/PCLMUL: -wsm; SHA: ${SHA_CHIP:--glm}). The
# lowered build is core2 code on SDE Merom. Each family: an unmutated control must equal the oracle,
# the mutated lowering must differ on (only) the tests of that family.
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then
  CW="-Wall -Wno-unused-function -Wno-unused-variable"
  # mutate_crypto <name> <defs+flags> <oracle chip> [opt flags...]
  mutate_crypto() {
    local name=$1 fe=$2 ochip=$3; shift 3
    if [ ! -s "$name.oracle.out" ]; then
      $CLANG -O2 $fe $CW "$HERE/crypto_equiv.c" -o "$name.oracle" || return 2
      "$SDE" $ochip -- ./"$name.oracle" > "$name.oracle.out" 2>/dev/null || return 2
    fi
    $CLANG -O2 $fe $CW -S -emit-llvm "$HERE/crypto_equiv.c" -o "$name.ll" || return 2
    SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" "$name.ll" -o "$name.bc" 2> /dev/null &&
    $CLANG -O2 "$name.bc" -o "$name.bin" -lm 2> /dev/null || return 2
    "$SDE" -mrm -- ./"$name.bin" > "$name.out" 2>/dev/null
    DIFFS=$(diff "$name.oracle.out" "$name.out" | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -z "$DIFFS" ] && cmp -s "$name.oracle.out" "$name.out"
  }
  # expect_cmut <label> <allowed-regex> <must-differ-regex> <name> <fe> <chip> <opt flags...>
  expect_cmut() {
    local label=$1 rx=$2 must=$3; shift 3
    if mutate_crypto "$@"; then echo "MUTATION NOT DETECTED ($label)"; fail=1; return; fi
    if [ -z "$DIFFS" ]; then echo "mutation run failed to build/run ($label)"; fail=1; return; fi
    local d bad=0 seen=0
    for d in $DIFFS; do echo "$d" | grep -q -E "$rx" || bad=1; echo "$d" | grep -q -E "$must" && seen=1; done
    if [ $bad = 1 ] || [ $seen = 0 ]; then echo "UNEXPECTED set of differing tests ($label): $DIFFS"; fail=1
    else echo "detected ($label): differing tests: $DIFFS"; fi
  }
  AESFE="-DCR_AES -maes -mssse3"
  PCLFE="-DCR_PCLMUL -mpclmul"
  SHAFE="-DCR_SHA -msha -mssse3 -msse4.1"
  echo "== mutation 13: one S-box output bit flipped"
  if mutate_crypto cm_aes "$AESFE" -wsm; then echo "control: lowered AES equals the oracle (ok)"; else echo "control FAILED: $DIFFS"; fail=1; fi
  expect_cmut "sbox bit" '^(aesenc|aesenclast|aeskeygenassist|sbox_|aes_single_bits|fips197_|aes[0-9]+_)' '^(aesenc|sbox_all256)' cm_aes "$AESFE" -wsm -swarog-debug-crypto-mutation=1
  echo "== mutation 14: ShiftRows direction swapped"
  expect_cmut "shiftrows" '^(aesenc|aesenclast|aesdec|aesdeclast|aes_single_bits|fips197_aes|aes[0-9]+_)' '^(aesenc|aesdec)$' cm_aes "$AESFE" -wsm -swarog-debug-crypto-mutation=2
  echo "== mutation 15: aeskeygenassist RCON off by one"
  expect_cmut "rcon" '^(aeskeygenassist|fips197_|aes[0-9]+_)' '^aeskeygenassist$' cm_aes "$AESFE" -wsm -swarog-debug-crypto-mutation=3
  echo "== mutation 16: a SHA rotate amount changed (sha1rnds4 rol5 -> rol6, sha256rnds2 Sigma1 ror11 -> ror12)"
  if mutate_crypto cm_sha "$SHAFE" ${SHA_CHIP:--glm}; then echo "control: lowered SHA equals the oracle (ok)"; else echo "control FAILED: $DIFFS"; fail=1; fi
  expect_cmut "sha rotate" '^(sha1rnds4_|sha256rnds2|sha1_|sha256_)' '^sha1rnds4_f0$' cm_sha "$SHAFE" ${SHA_CHIP:--glm} -swarog-debug-crypto-mutation=4
  case "$DIFFS" in *sha256rnds2*) echo "  (sha256rnds2 differs too)";; *) echo "MUTATION NOT DETECTED in sha256rnds2"; fail=1;; esac
  echo "== mutation 17: pclmulqdq imm half-select swapped"
  if mutate_crypto cm_pcl "$PCLFE" -wsm; then echo "control: lowered PCLMUL equals the oracle (ok)"; else echo "control FAILED: $DIFFS"; fail=1; fi
  expect_cmut "clmul imm" '^(clmul_imm|clmul_edge|ghash_)|^clmul_known$' '^clmul_imm01$' cm_pcl "$PCLFE" -wsm -swarog-debug-crypto-mutation=5
  case "$DIFFS" in *clmul_imm00*|*clmul_imm11*) echo "UNEXPECTED: imm 0x00/0x11 must be unaffected"; fail=1;; esac
  echo "== mutation 18: a data-dependent branch in the lowered clmul is rejected by the constant-time checker"
  $CLANG -O2 $PCLFE $CW -S -emit-llvm "$HERE/crypto_equiv.c" -o ctm.ll
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-ct-check ctm.ll -disable-output 2> ctm0.err && echo "control: checker accepts the real clmul (ok)" || { echo "control FAILED"; fail=1; }
  if SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-ct-check -swarog-debug-crypto-mutation=6 ctm.ll -disable-output 2> ctm1.err; then echo "MUTATION NOT DETECTED"; fail=1
  else echo "detected: $(grep -m1 VIOLATION ctm1.err | cut -c1-110)"; fi
  # the loop-free clmul helper (helpers/src/clmul.rs): core2 (clmul_ct64) through crypto_equiv.c,
  # pentium-m (clmul_ct32) through clmul_bulk.c against the instruction (natively if the host has
  # it, else SDE Westmere)
  bulk32() { # plugin: 0 if the lowered 32-bit pclmulqdq equals the instruction
    local F="-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H -mpclmul" run=()
    grep -q -w pclmulqdq /proc/cpuinfo || run=("${SDE%64}" -wsm --)
    SWAROG_TARGET_CPU=pentium-m $CLANG $F -DBULK_SW -fpass-plugin="$1" -c "$HERE/clmul_bulk.c" -o b32.sw.o &&
    $CLANG $F -c "$HERE/clmul_bulk.c" -o b32.hw.o && $CLANG -m32 -c "$HERE/start32.s" -o start32.o &&
    ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 b32.sw.o b32.hw.o start32.o /usr/lib32/libc.so.6 /usr/lib32/libgcc_s.so.1 -o b32.bin || return 2
    "${run[@]}" ./b32.bin 100000 > b32.out; grep -q ' 0 differ$' b32.out
  }
  expect_bulk32() { # label plugin
    bulk32 "$2"; case $? in 0) echo "MUTATION NOT DETECTED ($1, 32-bit)"; fail=1 ;; 2) echo "mutation run failed to build ($1, 32-bit)"; fail=1 ;;
      *) echo "detected ($1, 32-bit): $(tail -1 b32.out)" ;; esac
  }
  if bulk32 "$PLUGIN"; then echo "control: lowered 32-bit PCLMUL equals the instruction (ok)"; else echo "control FAILED (32-bit clmul)"; fail=1; fi
  echo "== mutation 60: clmul helper without the hole mask of one bit class (the carries of a column kept)"
  if build_mutant helpers60 helpers/src/clmul.rs 's/ | z3 & M0 << 3$/ | z3/'; then
    PLUGIN=$MUTANT expect_cmut "clmul hole mask" '^(clmul_|ghash_)' '^clmul_imm00$' cm_pcl "$PCLFE" -wsm
    expect_bulk32 "clmul hole mask" "$MUTANT"; fi
  echo "== mutation 61: clmul high half: the reversed product not shifted by one (64-bit)"
  if build_mutant helpers61 helpers/src/clmul.rs 's/\.reverse_bits() >> 1;/.reverse_bits();/'; then
    PLUGIN=$MUTANT expect_cmut "clmul reversal" '^(clmul_|ghash_)' '^clmul_imm00$' cm_pcl "$PCLFE" -wsm; fi
  echo "== mutation 62: clmul Karatsuba middle term without the low product (32-bit)"
  if build_mutant helpers62 helpers/src/clmul.rs 's/\^ lo \^ hi;/^ hi;/'; then expect_bulk32 "clmul karatsuba" "$MUTANT"; fi
else echo "== mutations 13-18 SKIPPED (no SDE: AES/SHA/PCLMUL oracle needs it)"; fi

# ---- fixes after stage 4: cmp predicates, vcvtps2ph rounding, FMA NaN rules, f32 round to odd ----
# Oracle: fp_equiv.c natively on SDE Haswell (FMA through fixed 231 forms, -DFMA_ASM_ORACLE); the
# lowered build is core2 code on SDE Merom. The unmutated control must equal the oracle.
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then
  FPFE="-mavx -mfma -mf16c -Wall -Wno-unused-function -Wno-unused-parameter -DITERS=4000"
  # always rebuilt (a few seconds): a cached oracle from an older fp_equiv.c would break the control
  $CLANG -O2 $FPFE -DFMA_ASM_ORACLE "$HERE/fp_equiv.c" -o fpm.oracle &&
  "$SDE" -hsw -- ./fpm.oracle > fpm.oracle.out 2>/dev/null
  $CLANG -O2 $FPFE -S -emit-llvm "$HERE/fp_equiv.c" -o fpm.ll
  FPN=fpm
  mutate_fp() { # opt flags...
    SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" $FPN.ll -o $FPN.bc 2> /dev/null &&
    $CLANG -O2 $FPN.bc -o $FPN.bin -lm 2> /dev/null || return 2
    "$SDE" -mrm -- ./$FPN.bin > $FPN.out 2>/dev/null
    DIFFS=$(diff $FPN.oracle.out $FPN.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s $FPN.out ] && [ -z "$DIFFS" ] && cmp -s $FPN.oracle.out $FPN.out
  }
  if mutate_fp; then echo "fp control: core2 lowering equals the oracle (ok)"; else echo "fp control FAILED: $DIFFS"; fail=1; fi
  # expect_fmut <label> <allowed-regex> <must-differ-regex> <opt flags...>
  expect_fmut() {
    local label=$1 rx=$2 must=$3; shift 3
    if mutate_fp "$@"; then echo "MUTATION NOT DETECTED ($label)"; fail=1; return; fi
    if [ -z "$DIFFS" ]; then echo "mutation run failed to build/run ($label)"; fail=1; return; fi
    local d bad=0 seen=0
    for d in $DIFFS; do echo "$d" | grep -q -E "$rx" || bad=1; echo "$d" | grep -q -E "$must" && seen=1; done
    if [ $bad = 1 ] || [ $seen = 0 ]; then echo "UNEXPECTED set of differing tests ($label): $DIFFS"; fail=1
    else echo "detected ($label): $(echo $DIFFS | wc -w) differing tests, e.g. $(echo $DIFFS | cut -d' ' -f1-4)"; fi
  }
  CMPHI='^cmp_(ps|pd|ss|sd|ps256|pd256)_(8|9|1[0-5]|2[4-9]|3[01])$'
  echo "== mutation 19: cmp predicate reduced to imm[2:0] (the old bug, now in the lowering)"
  expect_fmut "cmp imm[2:0]" "$CMPHI" '^cmp_ps_8$' -swarog-debug-fp-mutation=1
  echo "== mutation 20: cmp predicate >= 8 kept as a native SSE compare (immediate-dependent feature ignored)"
  expect_fmut "cmp imm feature" '^cmp_(ps|pd|ss|sd)_(8|9|1[0-5]|2[4-9]|3[01])$' '^cmp_sd_24$' -swarog-debug-fp-mutation=2
  echo "== mutation 21: vcvtps2ph imm bit 2 ignores MXCSR.RC"
  expect_fmut "vcvtps2ph mxcsr" '^cvtps2ph(256)?_(4|5|7|12|255)_rc[123]$' '^cvtps2ph_4_rc1$' -swarog-debug-fp-mutation=3
  echo "== mutation 22: vcvtps2ph imm 1..3 rounds to nearest even"
  expect_fmut "vcvtps2ph directed" '^cvtps2ph(256)?_(1|2|3|9)_rc[0-3]$' '^cvtps2ph_1_rc0$' -swarog-debug-fp-mutation=4
  FMAT='^(fm|fnm|contract)'
  echo "== mutation 23: FMA without the NaN rules (plain llvm.fma, the old lowering)"
  expect_fmut "fma no nan rules" "$FMAT" '^fmadd_ps$' -swarog-debug-fma-mutation=1
  echo "== mutation 24: FMA NaN priority b before a"
  expect_fmut "fma nan priority" "$FMAT" '^fmadd_ps$' -swarog-debug-fma-mutation=2
  echo "== mutation 25: FMA negation of a NaN operand (no fneg look-through)"
  expect_fmut "fma fneg" '^(fmsub|fnmadd|fnmsub|fmsubadd)' '^fnmadd_ps$' -swarog-debug-fma-mutation=3
  echo "== mutation 26: FMA invalid result is the positive default NaN"
  expect_fmut "fma default nan" "$FMAT" '^fmadd_pd$' -swarog-debug-fma-mutation=4
  echo "== mutation 27: exact FMA helper loses the sticky bit (rounding of the fused result)"
  # both places that keep it; f64 ties in fp_equiv.c depend on the far one, the Rust tests of the
  # helper (swarog-helpers-rust) also see the near one alone
  if build_mutant helpers27 helpers/src/fma.rs 's/^\( *let lost = \).*/\1false;/; s/(small != 0) as u128/0/'; then
    PLUGIN=$MUTANT expect_fmut "fma sticky" "$FMAT" '^fmadd_pd$'; fi
  # f32 FMA by rounding to odd in double (default for f32 on core2: SSE2); f64 stays integer
  FMAT32='^(fm|fnm|contract)[a-z]*_(ps|ps256|ss)$'
  echo "== mutation 28: f32 round-to-odd FMA without the odd fix-up (double rounding)"
  expect_fmut "fma odd fix" "$FMAT32" '^fmadd_ps$' -swarog-debug-fma-mutation=6
  echo "== mutation 29: f32 round-to-odd FMA with TwoSum missing its (c - bb) correction term"
  expect_fmut "fma twosum" "$FMAT32" '^fmadd_ps$' -swarog-debug-fma-mutation=7
  echo "== mutation 30: f32 round-to-odd fix-up as 'bits | 1' (wrong side when s was rounded up)"
  expect_fmut "fma odd step" "$FMAT32" '^fmadd_ps$' -swarog-debug-fma-mutation=8
  echo "== control: the integer f32 helper (-swarog-fma-impl=int) also equals the oracle"
  if mutate_fp -swarog-fma-impl=int; then echo "fp control (int f32 helper) ok"; else echo "fp control (int f32 helper) FAILED: $DIFFS"; fail=1; fi
  echo "== mutation 50: f32 FMA fast path without the midpoint test (double rounding at float ties)"
  expect_fmut "fma fast midpoint" "$FMAT32" '^fmadd_ps$' -swarog-debug-fma-mutation=9
  echo "== mutation 51: f32 FMA fast path also for denormal results (double rounding on the denormal grid)"
  expect_fmut "fma fast denormal" "$FMAT32" '^fmadd_ps256$' -swarog-debug-fma-mutation=10
  # rounding and half <-> float (round_equiv.c), same method
  FPN=rnm
  $CLANG -O2 -mavx -mf16c "$HERE/round_equiv.c" -o rnm.oracle &&
  "$SDE" -hsw -- ./rnm.oracle > rnm.oracle.out 2>/dev/null
  $CLANG -O2 -mavx -mf16c -S -emit-llvm "$HERE/round_equiv.c" -o rnm.ll
  if mutate_fp; then echo "round control: core2 lowering equals the oracle (ok)"; else echo "round control FAILED: $DIFFS"; fail=1; fi
  echo "== mutation 36: floor/ceil compare x - trunc(x) with 0 (a denormal x is flushed under FTZ)"
  expect_fmut "round ftz" '^([ps][sd](256)?_[12]|(floor|ceil)_v?[0-9]?f[0-9]+)_ftz$' '^ps_1_ftz$' -swarog-debug-fp-mutation=5
  echo "== mutation 37: f32 rounding truncates with cvtps2dq instead of cvttps2dq"
  expect_fmut "round cvtps2dq" '^([ps]s(256)?_[0-3]|(floor|ceil|trunc|roundeven|round)_(f32|v[38]f32))_' '^ps_3_rc2$' -swarog-debug-fp-mutation=6
  echo "== mutation 38: half to float does not quiet a signalling NaN"
  expect_fmut "half snan" '^(ph2ps(256)?|sh2ss|h2d)_' '^ph2ps_rc0$' -swarog-debug-fp-mutation=7
  echo "== mutation 39: float to half ignores MXCSR.DAZ"
  expect_fmut "half daz" '^(f2h(_v[48])?|h_ops)_(daz|dazftz|all)$' '^f2h_all$' -swarog-debug-fp-mutation=8
  echo "== mutation 41: half to float gives -0 for a +0 half when MXCSR.RC rounds down (0.5 - 0.5)"
  expect_fmut "half zero sign" '^(ph2ps(256)?|sh2ss|h2d|h_ops)_rc1$' '^ph2ps_rc1$' -swarog-debug-fp-mutation=9
  # permd/permps on AVX (Ivy Bridge): swarog_equiv.c lowered for ivybridge, run on SDE -ivb
  ITERS_P=2000
  $CLANG -O2 -mavx2 -mfma -mf16c -w -DITERS=$ITERS_P "$HERE/swarog_equiv.c" -o pvm.oracle &&
  "$SDE" -hsw -- ./pvm.oracle > pvm.oracle.out 2>/dev/null
  $CLANG -O2 -mavx2 -mfma -mf16c -w -DITERS=$ITERS_P -S -emit-llvm "$HERE/swarog_equiv.c" -o pvm.ll
  mutate_ivb() {
    SWAROG_TARGET_CPU=${PM_CPU:-ivybridge} $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" pvm.ll -o pvm.bc 2> /dev/null &&
    $CLANG -O2 pvm.bc -o pvm.bin -lm 2> /dev/null || return 2
    "$SDE" ${PM_SDE:--ivb} -- ./pvm.bin > pvm.out 2>/dev/null
    DIFFS=$(diff pvm.oracle.out pvm.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s pvm.out ] && [ -z "$DIFFS" ] && cmp -s pvm.oracle.out pvm.out
  }
  if mutate_ivb; then echo "permd control: ivybridge lowering equals the oracle (ok)"; else echo "permd control FAILED: $DIFFS"; fail=1; fi
  for pm in "52 1 index bit 3 instead of bit 2" "53 2 the 128-bit halves swapped"; do
    set -- $pm; echo "== mutation $1: permd/permps on AVX: ${pm#* * }"
    if mutate_ivb -swarog-debug-perm-mutation=$2; then echo "MUTATION NOT DETECTED"; fail=1
    elif [ "$DIFFS" = "permd permps " ]; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  done
  # the same program for a CPU without SSSE3, run on SDE -p4p
  mutate_sse2() { PM_CPU=x86-64 PM_SDE=-p4p mutate_ivb "$@"; }
  if mutate_sse2; then echo "shuffle control: x86-64 lowering equals the oracle (ok)"; else echo "shuffle control FAILED: $DIFFS"; fail=1; fi
  for pm in "70 1 pshufb ignores index bit 7|pshuf_b pshuf_b_128 " "71 2 vpermd also compares index bit 3|permd permps "; do
    set -- ${pm%%|*}; echo "== mutation $1: variable shuffles without SSSE3/AVX: ${pm%%|*}"
    if mutate_sse2 -swarog-debug-shuffle-mutation=$2; then echo "MUTATION NOT DETECTED"; fail=1
    elif [ "$DIFFS" = "${pm#*|}" ]; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  done
  echo "== mutation 40: the rules for floor & co. / half removed: library calls appear"
  $CLANG -O2 -mavx -mf16c -c "$HERE/round_equiv.c" -o rnm.native.o
  new_syms() { SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$@" rnm.ll -o rns.bc 2> /dev/null &&
    $CLANG -O2 -c rns.bc -o rns.o 2> /dev/null || return 2; "$HERE/check-new-symbols.sh" rnm.native.o rns.o; }
  if new_syms; then echo "control: no new undefined symbol (ok)"; else echo "control FAILED"; fail=1; fi
  for m in generic.round:floorf generic.half-to-float:__extendhfsf2 generic.float-to-half:__truncsfhf2; do
    if [ "$(new_syms -swarog-debug-drop-rule=${m%%:*} | grep -c -w -- "${m#*:}")" = 1 ]; then echo "detected (${m%%:*}): ${m#*:}"
    else echo "MUTATION NOT DETECTED (${m%%:*})"; fail=1; fi
  done
  # AVX-512 logic and shifts, lowered for core2 and run natively against SDE Skylake-X
  AFE="-mavx512f -mavx512bw -mavx512vl -w"
  $CLANG -O2 $AFE "$HERE/avx512logic_equiv.c" -o lg.oracle &&
  "$SDE" -skx -- ./lg.oracle > lg.oracle.out 2>/dev/null
  $CLANG -O2 $AFE -S -emit-llvm "$HERE/avx512logic_equiv.c" -o lg.ll
  mutate_logic() { # <plugin> [opt flags...]
    local p=$1; shift
    SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$p" -passes=swarog-lower "$@" lg.ll -o lg.bc 2> lg.err &&
    $CLANG -O2 -march=core2 lg.bc -o lg.bin 2>> lg.err || return 2
    ./lg.bin > lg.out 2>/dev/null
    DIFFS=$(diff lg.oracle.out lg.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s lg.out ] && [ -z "$DIFFS" ] && cmp -s lg.oracle.out lg.out
  }
  expect_logic() { # <number> <text> <exact differing tests> <plugin> [opt flags...]
    local n=$1 text=$2 want=$3; shift 3
    echo "== mutation $n: $text"
    if mutate_logic "$@"; then echo "MUTATION NOT DETECTED"; fail=1
    elif [ "$DIFFS" = "$want" ]; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  }
  if mutate_logic "$PLUGIN"; then echo "avx512 logic control: core2 lowering equals the oracle (ok)"; else echo "avx512 logic control FAILED: $DIFFS"; fail=1; fi
  expect_logic 90 "pternlog with operands b and c exchanged" \
    "ternlog_d128 ternlog_d256 ternlog_d512 ternlog_q128 ternlog_q256 ternlog_q512 " "$PLUGIN" -swarog-debug-logic-mutation=1
  if build_mutant rules91 rules/avx512.automagicon '/"id": "avx512.psrli"/,/"oracle"/s/"shift": "lshr"/"shift": "ashr"/'; then
    expect_logic 91 "psrli of dwords and qwords shifts in the sign (rule argument)" "psrli_d512 psrli_q512 " "$MUTANT"
  fi
  if build_mutant rules92 rules/avx512.automagicon '/"id": "avx512vl.psrai.q"/,/"oracle"/s/"shift": "ashr"/"shift": "lshr"/'; then
    expect_logic 92 "128 and 256-bit psraiq shifts in zeros (rule argument)" "psrai_q256 psrai_q128 " "$MUTANT"
  fi
else echo "== mutations 19-30, 36-41, 50-53, 70, 71, 90-92 SKIPPED (no SDE: Haswell oracle needs it)"; fi

echo "== mutation 31: rule file with a wrong feature spec (CRC32 requires sse4.2 instead of crc32)"
table_fails() { PLUGIN=$1 WORK=$WORK/table-$2 GROUPS_RUN=table "$HERE/run-tests.sh" 2>&1 | sed -n 's/^  \(table\/.*[^ ]\)  *FAIL.*/\1/p'; }
[ -z "$(table_fails "$PLUGIN" control)" ] && echo "control: test group table passes (ok)" || { echo "control FAILED"; fail=1; }
if build_mutant rules31 rules/sse.automagicon 's/"requires": "crc32"/"requires": "sse4.2"/'; then
  m31=$(table_fails "$MUTANT" mutant)
  if [ "$(echo "$m31" | grep -c -E '^table/(feature sse42.crc32.32.8 |crc32 on [+]sse4.2 without [+]crc32)')" = 2 ] && [ "$(echo "$m31" | wc -l)" = 2 ]; then
    echo "detected by test group table:"; echo "$m31" | sed 's/^/  /'
  else echo "MUTATION NOT DETECTED, or unexpected failures: $m31"; fail=1; fi
  echo "== mutation 33: the plugin of mutation 31 against the committed support matrix"
  check_matrix() { python3 -I "$ROOT/tools/automagicon/matrix.py" --rules "$1" check --llvm "$LLVM_MAJOR" --opt "$OPT" --plugin "$2"; }
  if check_matrix "$ROOT/rules" "$PLUGIN" > m33.txt 2>&1; then echo "control: the matrix is up to date (ok)"; else echo "control FAILED: $(tail -3 m33.txt)"; fail=1; fi
  if check_matrix "$(dirname "$MUTANT")/../src" "$MUTANT" > m33.txt 2>&1; then echo "MUTATION NOT DETECTED"; fail=1
  elif [ "$(grep -c '^stale: llvm.x86.sse42.crc32.*requires: committed "crc32", now "sse4.2"' m33.txt)" = 4 ]; then echo "detected: $(head -1 m33.txt)"
  else echo "UNEXPECTED output of the matrix check: $(head -3 m33.txt)"; fail=1; fi
fi
if [ $CHK = 1 ]; then
  echo "== mutation 32: rule file with a swapped signedness argument (sse41.packusdw saturates as signed)"
  if mutate_equiv sse41m sse41_equiv.c; then echo "control: lowered SSE4.1 equals the oracle (ok)"; else echo "control FAILED"; fail=1; fi
  if build_mutant rules32 rules/sse.automagicon '/"id": "sse41.packusdw"/,/"oracle"/s/"saturation": "unsigned"/"saturation": "signed"/'; then
    PLUGIN=$MUTANT mutate_equiv sse41m sse41_equiv.c; rc=$?
    m32=$(diff sse41m.oracle.out sse41m.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    if [ $rc = 1 ] && [ "$m32" = "packus_epi32 " ]; then echo "detected: differing tests: $m32"
    else echo "MUTATION NOT DETECTED, or unexpected set of differing tests (exit $rc): $m32"; fail=1; fi
  fi
else echo "== mutation 32 SKIPPED (no SSE4.2 oracle: set SDE or run on an SSE4.2 host)"; fi

helpers_fail() { PLUGIN=$1 WORK=$WORK/helpers-$2 GROUPS_RUN=helpers "$HERE/run-tests.sh" 2>&1 | sed -n 's/^  \(helpers\/.*[^ ]\)  *FAIL.*/\1/p'; }
echo "== mutation 34: helpers linked with the attributes of the Rust build, compiled for Haswell"
if [ -z "$(helpers_fail "$PLUGIN" control)" ]; then echo "control: test group helpers passes (ok)"; else echo "control FAILED"; fail=1; fi
# the pass drops the attributes when it links a helper; the flag leaves them in place
printf '%s\n' 'double use_f64(double a, double b, double c) { return __builtin_fma(a, b, c); }' > hm.c
$CLANG -O2 -mfma -S -emit-llvm hm.c -o hm.ll
if build_mutant helpers34 helpers/src/fma.rs 's/^\( *\)#\[no_mangle\]/\1#[no_mangle] #[target_feature(enable = "bmi2,avx2")]/; s/pub extern "C" fn/pub unsafe extern "C" fn/'; then
  hm() { SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$MUTANT" -passes=swarog-lower "$@" hm.ll -S -o hm.core2.ll && ! grep -q -E 'bmi2|avx2|probe-stack' hm.core2.ll; }
  if hm; then echo "control: the pass removes the target features of a helper (ok)"; else echo "control FAILED"; fail=1; fi
  if hm -swarog-debug-keep-helper-attributes; then echo "MUTATION NOT DETECTED"; fail=1
  else echo "detected: $(grep -o -m1 'attributes .*' <(grep -E 'bmi2|avx2|probe-stack' hm.core2.ll) | cut -c1-100)"; fi
fi
echo "== mutation 35: a helper that calls another function; a rule that does not name its helper"
refused() { ! SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$MUTANT" -passes=swarog-lower hm.ll -o /dev/null 2> hm.err && grep -q "$1" hm.err; }
if build_mutant helpers35 helpers/src/fma.rs 's/a \* b + c$/unsafe { extern "C" { fn abort() -> !; } abort() }/'; then
  if refused 'swarog: helper fma_f64: calls abort'; then echo "detected: $(grep -m1 'swarog: helper' hm.err)"; else echo "MUTATION NOT DETECTED (external call)"; fail=1; fi
fi
if build_mutant rules35 rules/fma.automagicon 's/"fma_f32", "fma_f64"/"fma_f32"/'; then
  if refused 'swarog: helper fma_f64: not named by rule generic.fma'; then echo "detected: $(grep -m1 'swarog: helper' hm.err)"; else echo "MUTATION NOT DETECTED (rule)"; fail=1; fi
fi

echo "== mutations 80-82: the system calls of SWARog Runtime"
rt_build() { $CLANG -O2 -mrdrnd -mrdseed -mrdpid -Xclang -disable-llvm-passes -S -emit-llvm "$HERE/runtime_run.c" -o rtm.ll &&
  SWAROG_TARGET_CPU=core2 SWAROG_ALLOW=rdseed-getrandom $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,default<O2>' "$@" rtm.ll -S -o rtm.low.ll 2> rtm.err &&
  $CLANG -O2 rtm.low.ll -o rtm.bin; }
if rt_build && ./rtm.bin > /dev/null && ./rtm.bin blocked > /dev/null && grep -q -E 'shl i32 %[^,]*, 12' rtm.low.ll; then echo "control: the runtime test passes (ok)"
else echo "control FAILED"; fail=1; fi
# In runtime_run.c the function is inlined before LLVM can merge calls, so this one is checked in IR.
two_calls() { SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,function(early-cse)' "$@" "$HERE/runtime_two.ll" -S -o two.ll && grep -c 'call .*@swarog.rt.random.64' two.ll; }
n=$(two_calls); if [ "$n" = 2 ]; then echo "control: two rdrand are two calls (ok)"; else echo "control FAILED: $n calls"; fail=1; fi
n=$(two_calls -swarog-debug-runtime-mutation=1); if [ "$n" = 1 ]; then echo "detected (80, calls merged)"; else echo "MUTATION NOT DETECTED (80): $n calls"; fail=1; fi
if rt_build -swarog-debug-runtime-mutation=2 && ! ./rtm.bin blocked > rtm.out; then echo "detected (81, failure reported as success): $(head -1 rtm.out)"; else echo "MUTATION NOT DETECTED (81)"; fail=1; fi
if rt_build -swarog-debug-runtime-mutation=3 && ! grep -q -E 'shl i32 %[^,]*, 12' rtm.low.ll; then echo "detected (82, node number at bit 8)"; else echo "MUTATION NOT DETECTED (82)"; fail=1; fi

echo "== mutation 83: a lowering that makes invalid IR must stop clang, which does not verify"
wide() { SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin="$PLUGIN" -O2 -Wno-override-module "$@" -c "$HERE/wide_chunks.ll" -o wide.o 2> wide.err; }
if wide; then echo "control: wide vectors build (ok)"; else echo "control FAILED: $(head -1 wide.err)"; fail=1; fi
if ! wide -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-join-mask && grep -q 'the lowered module is not valid IR' wide.err; then echo "detected (83): $(head -1 wide.err)"
else echo "MUTATION NOT DETECTED (83)"; fail=1; fi

for g in "$HERE"/groups/*-mutation.sh; do . "$g"; done

[ $fail -eq 0 ] && echo "mutation checks: all detected" || echo "mutation checks: FAILED"
exit $fail
