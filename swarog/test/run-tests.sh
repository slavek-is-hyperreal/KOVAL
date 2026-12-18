#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# SWARog test matrix. Prints PASS/FAIL per test and a final tally.
#
# Env:
#   PLUGIN  path to SWARogLower.so      (default: <swarog>/build/SWARogLower.so)
#   SDE     path to the sde64 binary    (unset/missing: SDE-dependent tests are SKIPPED)
#   WORK    scratch directory           (default: $TMPDIR/swarog-test-$$-work)
#   CLANG   clang binary                (default clang-18)
#   GROUPS_RUN  space separated subset of: equiv strip neg optin scan
#
# Test groups are data driven. To add a stage, add a group function and one
# line to GROUP_TABLE:
#   name | oracle SDE chip | what it checks
# SDE oracle chips by feature (the chip must HAVE the feature natively):
#   AVX2/BMI/FMA   -hsw      CRC32/SSE4.2/POPCNT  -nhm     AES/PCLMUL  -wsm
#   SHA            -glm (Goldmont) or -cnl (XED: GOLDMONT/CANNONLAKE decode SHA, SKYLAKE does not)
#   RTM (XED decodes xbegin on HASWELL and later; SDE -hsw: verify at run time)
# A rung is "name|cpu|clang flags|run mode"; run mode is an SDE chip (-ivb,
# -p4p, ...) or "native". Negative tests use expect_error: the build must FAIL
# (non-zero exit), every given regex must appear in the diagnostics, and the
# failure must come from the pass, never from an llc crash ("Cannot select").
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
PLUGIN=${PLUGIN:-$ROOT/build/SWARogLower.so}
SDE=${SDE:-}
CLANG=${CLANG:-clang-18}
export TMPDIR=${TMPDIR:-$ROOT/build/tmp}
mkdir -p "$TMPDIR"
WORK=${WORK:-$TMPDIR/swarog-test-work}
GROUPS_RUN=${GROUPS_RUN:-"equiv strip neg optin scan"}
mkdir -p "$WORK"; cd "$WORK" || exit 2
[ -f "$PLUGIN" ] || { echo "plugin not found: $PLUGIN"; exit 2; }
HAVE_SDE=0; [ -n "$SDE" ] && [ -x "$SDE" ] && HAVE_SDE=1
SDE32=${SDE32:-${SDE%64}}
sde()   { local chip=$1; shift; prlimit --core=0 timeout 600 "$SDE" "$chip" -- "$@"; }
sde32() { local chip=$1; shift; prlimit --core=0 timeout 600 "$SDE32" "$chip" -- "$@"; }
SDE_DIR=$(dirname "${SDE:-/nonexistent/sde64}")
export SDE_DIR
CHECKISA=$ROOT/tools/check-isa.sh
SCAN=$ROOT/tools/scan-asm.sh

TOTAL=0; FAILS=0; SKIPPED=0
ok()   { TOTAL=$((TOTAL+1)); printf '  %-58s PASS\n' "$1"; }
bad()  { TOTAL=$((TOTAL+1)); FAILS=$((FAILS+1)); printf '  %-58s FAIL %s\n' "$1" "${2:-}"; }
skip() { SKIPPED=$((SKIPPED+1)); printf '  %-58s SKIP (%s)\n' "$1" "$2"; }
check() { local n=$1; shift; if "$@" > "$WORK/last.out" 2>&1; then ok "$n"; else bad "$n" "$(head -c 300 "$WORK/last.out" | tr '\n' ' ')"; fi; }

# swarog_cc <cpu> <allow> <clang args...>
swarog_cc() { local cpu=$1 allow=$2; shift 2; SWAROG_TARGET_CPU=$cpu SWAROG_ALLOW=$allow $CLANG -fpass-plugin="$PLUGIN" "$@"; }

# expect_error <name> <cpu> <allow> "<clang flags>" <src> <regex>...
# The pass must fail the build and print each regex.
expect_error() {
  local name=$1 cpu=$2 allow=$3 flags=$4 src=$5; shift 5
  local err="$WORK/$name.err"
  if swarog_cc "$cpu" "$allow" $flags -c "$src" -o "$WORK/$name.o" 2> "$err"; then
    bad "$name" "build succeeded but an error was expected"; return; fi
  if grep -q -E "Cannot select|PLEASE submit a bug|Stack dump" "$err"; then
    bad "$name" "backend crash instead of a pass diagnostic"; return; fi
  local r
  for r in "$@"; do
    grep -q -E -- "$r" "$err" || { bad "$name" "missing diagnostic: $r"; return; }
  done
  ok "$name"
}

# ---------------------------------------------------------------- equiv group
# group_equiv <name> <src> <frontend flags> <oracle chip> <rung>...
group_equiv() {
  local gname=$1 src=$2 FE=$3 oracle=$4; shift 4
  local RUNGS=("$@")
  if [ $HAVE_SDE = 0 ]; then skip "equiv/$gname" "SDE unset"; return; fi
  echo "== equiv/$gname: native oracle under sde $oracle"
  $CLANG -O2 $FE "$src" -o "$gname.oracle" -lm || { bad "equiv/$gname oracle build"; return; }
  sde "$oracle" ./"$gname.oracle" > "$gname.oracle.out" 2> "$gname.oracle.err" || { bad "equiv/$gname oracle run"; return; }
  wc -l < "$gname.oracle.out"
  local rungs_used=() R name cpu flags mode
  for R in "${RUNGS[@]}"; do
    IFS='|' read -r name cpu flags mode <<<"$R"
    local n="$gname.$name"; rungs_used+=("$n")
    if [[ "$flags" == *-m32* ]]; then
      # 32-bit: no 32-bit libc development files on the host; compile, then
      # link by hand against the 32-bit runtime libraries with our own _start.
      if ! SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin="$PLUGIN" -c "$src" -o "$n.o" 2> "$n.err" ||
         ! $CLANG -m32 -c "$HERE/start32.s" -o start32.o 2>> "$n.err" ||
         ! ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$n.o" start32.o \
              /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$n.bin" 2>> "$n.err"; then
        echo "$n: BUILD FAIL"; head -5 "$n.err"; continue
      fi
    elif ! SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin="$PLUGIN" "$src" -o "$n.bin" -lm 2> "$n.err"; then
      echo "$n: COMPILE FAIL"; head -5 "$n.err"; continue
    fi
    if [ "$mode" = native ]; then prlimit --core=0 ./"$n.bin" > "$n.out" 2> "$n.rerr"
    elif [[ "$flags" == *-m32* ]]; then sde32 "$mode" ./"$n.bin" > "$n.out" 2> "$n.rerr"
    else sde "$mode" ./"$n.bin" > "$n.out" 2> "$n.rerr"; fi
    echo "$n: exit=$? lines=$(wc -l < "$n.out")"
    # every lowered binary must contain nothing outside the rung's CPU (XED)
    SCAN_CHECKS=$((${SCAN_CHECKS:-0}+1))
    if ! "$SCAN" bin "$n.bin" --cpu "$cpu" > "$n.scan" 2>&1; then
      SCAN_FAILS=$((${SCAN_FAILS:-0}+1)); echo "$n: scan-asm FOUND out-of-target instructions"; tail -3 "$n.scan"
    fi
  done
  echo
  printf '%-26s' test; for n in "${rungs_used[@]}"; do printf ' %-12s' "${n#$gname.}"; done; echo
  local t h got c=0 f=0
  while read -r t h; do
    printf '%-26s' "$t"
    for n in "${rungs_used[@]}"; do
      if [ ! -s "$n.out" ]; then printf ' %-12s' "-"; f=$((f+1)); c=$((c+1)); continue; fi
      c=$((c+1))
      got=$(grep "^$t " "$n.out" | cut -d' ' -f2)
      if [ "$got" = "$h" ]; then printf ' %-12s' PASS; else printf ' %-12s' FAIL; f=$((f+1)); fi
    done; echo
  done < "$gname.oracle.out"
  echo "equiv/$gname checks: $c, failures: $f"
  TOTAL=$((TOTAL+c)); FAILS=$((FAILS+f)); EQUIV_CHECKS=$((${EQUIV_CHECKS:-0}+c))
}

run_equiv() {
  group_equiv avx2 "$HERE/swarog_equiv.c" "-mavx2 -mfma -mf16c -Wall -Wno-unused-function" -hsw \
    "ivb-O2|ivybridge|-O2|-ivb" \
    "ivb-O0|ivybridge|-O0|-ivb" \
    "ivb-native|ivybridge|-O2|native" \
    "x86-64-O2|x86-64|-O2|-p4p" \
    "x86-64-O0|x86-64|-O0|-p4p" \
    "pentium-m-m32|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|-p4" \
    "pentium-m-m32-nat|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|native"
  # Stages 2-5 add groups here, e.g.:
  #   group_equiv crc32 $HERE/crc32_equiv.c "-msse4.2" -nhm "core2|core2|-O2|-mrm" ...
}

# ---------------------------------------------------------------- strip group
# Compile with every extension on, lower for a CPU that has none of them: the
# result must contain no instruction outside the CPU (objdump based check-isa
# and XED based scan-asm).
run_strip() {
  echo "== strip: every feature removed down to the target"
  local ALLF="-msse4.2 -mbmi -mbmi2 -mavx2 -mfma -maes -mpopcnt -mlzcnt -mmovbe -mpclmul -mf16c"
  local c lvl
  for c in "core2:core2" "x86-64:x86-64" "ivybridge:ivb" "pentium-m:pentium-m"; do
    local cpu=${c%%:*} lvl=${c##*:} extra=""
    [ "$cpu" = pentium-m ] && extra="-m32 -ffreestanding"
    if ! swarog_cc "$cpu" "" -O2 $ALLF $extra -c "$HERE/feat_strip.c" -o "strip-$cpu.o" 2> "strip-$cpu.err"; then
      bad "strip/$cpu build" "$(head -c 200 strip-$cpu.err)"; continue; fi
    check "strip/$cpu check-isa ($lvl)" "$CHECKISA" "strip-$cpu.o" "$lvl"
    if [ $HAVE_SDE = 1 ]; then check "strip/$cpu scan-asm" "$SCAN" bin "strip-$cpu.o" --cpu "$cpu"
    else skip "strip/$cpu scan-asm" "SDE unset"; fi
  done
  # control: without the pass the same flags DO use those instructions
  $CLANG -O2 $ALLF -c "$HERE/feat_strip.c" -o strip-native.o
  if "$CHECKISA" strip-native.o core2 > /dev/null 2>&1; then bad "strip/control (native must contain core2-foreign insns)"
  else ok "strip/control (native build is detected as out-of-target)"; fi
  # explicit feature list instead of a CPU name: only +sse2 -> no SSE3+ at all
  SWAROG_TARGET_FEATURES="+sse2,+cx8,+fxsr,+mmx,+x87" swarog_cc "" "" -O2 $ALLF -c "$HERE/feat_strip.c" -o strip-feat.o 2> strip-feat.err
  check "strip/explicit features build" test -s strip-feat.o
  check "strip/explicit features check-isa (x86-64)" "$CHECKISA" strip-feat.o x86-64
  # attributes are exactly the target set
  $CLANG -O2 $ALLF -S -emit-llvm "$HERE/feat_strip.c" -o strip.ll
  SWAROG_TARGET_CPU=core2 opt-18 -load-pass-plugin="$PLUGIN" -passes=swarog-lower strip.ll -S -o strip.core2.ll 2> /dev/null
  check "strip/attributes exactly core2" bash -c "! grep -q -E '\\+(avx|sse4|bmi|aes|popcnt|lzcnt|movbe|fma)' strip.core2.ll && grep -q 'target-cpu\"=\"core2\"' strip.core2.ll && grep -q '+ssse3' strip.core2.ll"
}

# ---------------------------------------------------------------- neg group
run_neg() {
  echo "== neg: hard errors / opt-ins, all reported in one run"
  local F="-mrdrnd -mrdseed -mrtm -mclflushopt -mclwb -O2"
  expect_error neg-default core2 "" "$F" "$HERE/neg_hard.c" \
    "cannot lower llvm.x86.rdrand.32 in function .*hardware entropy.*\(target core2\)" \
    "cannot lower llvm.x86.rdseed.32 in function " \
    "in function use_rdrand \\(via _rdrand32_step\\)" \
    "in function use_rdrand_b \\(via _rdrand32_step\\)" \
    "cannot lower llvm.x86.xbegin in function .*-swarog-allow=rtm-abort" \
    "cannot lower llvm.x86.clflushopt in function .*-swarog-allow=clflush-nop" \
    "cannot lower llvm.x86.clwb in function "
  # opt-ins do not cover RDRAND/RDSEED: still fails, and says so
  expect_error neg-allow-not-enough core2 "rtm-abort,clflush-nop" "$F" "$HERE/neg_hard.c" \
    "cannot lower llvm.x86.rdrand.32" "cannot lower llvm.x86.rdseed.32"
  check "neg-allow-not-enough: opt-ins accepted (no xbegin/clflush/clwb errors)" bash -c "! grep -E 'cannot lower llvm.x86.(xbegin|xend|clflushopt|clwb)' neg-allow-not-enough.err"
  # a target that HAS the feature keeps the instruction native
  cat > neg_rdrand_only.c <<'EOS'
#include <immintrin.h>
unsigned f_rdrand(unsigned *o) { return _rdrand32_step(o); }
EOS
  check "neg/target-has-feature (ivybridge keeps rdrand)" bash -c "SWAROG_TARGET_CPU=ivybridge $CLANG -fpass-plugin=$PLUGIN -O2 -mrdrnd -c neg_rdrand_only.c -o neg3.o && objdump -d neg3.o | grep -q rdrand"
  # unknown / Hard classes with other intrinsics
  cat > neg_misc.c <<'EOS'
#include <immintrin.h>
unsigned long long f_rdpkru(void) { return _rdpkru_u32(); }
void f_wrpkru(unsigned v) { _wrpkru(v); }
void f_serialize(void) { _serialize(); }
EOS
  expect_error neg-pku-serialize core2 "" "-mpku -mserialize -O2" neg_misc.c \
    "cannot lower llvm.x86.rdpkru" "cannot lower llvm.x86.wrpkru" "cannot lower llvm.x86.serialize"
  # an unsupported (not yet lowered) crypto intrinsic: a pass diagnostic, not an llc crash
  cat > neg_crc.c <<'EOS'
#include <immintrin.h>
unsigned f_crc(unsigned c, unsigned v) { return _mm_crc32_u32(c, v); }
EOS
  expect_error neg-crc32-unsupported core2 "" "-msse4.2 -O2" neg_crc.c \
    "cannot lower llvm.x86.sse42.crc32.32.32 in function .*target lacks sse4.2"
}

# ---------------------------------------------------------------- optin group
run_optin() {
  echo "== optin: -swarog-allow=rtm-abort,clflush-nop"
  if ! swarog_cc core2 "rtm-abort,clflush-nop" -O2 -mrtm -mclflushopt -mclwb "$HERE/optin_run.c" -o optin.bin 2> optin.err; then
    bad "optin build" "$(head -c 200 optin.err)"; return; fi
  check "optin warnings name the function" bash -c "grep -q \"warning: opt-in 'rtm-abort': lowering llvm.x86.xbegin in function\" optin.err && grep -q \"opt-in 'clflush-nop': lowering llvm.x86.clflushopt in function\" optin.err"
  check "optin binary has no xbegin/clflushopt/clwb" bash -c "! objdump -d optin.bin | grep -q -E 'xbegin|xend|xtest|clflushopt|clwb'"
  check "optin binary uses clflush (target core2 has it)" bash -c "objdump -d optin.bin | grep -q 'clflush'"
  if [ $HAVE_SDE = 1 ]; then
    sde -mrm ./optin.bin > optin.out 2> optin.rerr
    check "optin run on merom: xbegin aborts every time" grep -q "^rtm started=0 fallback=4 xtest=0 buf=0$" optin.out
    check "optin scan-asm clean for core2" "$SCAN" bin optin.bin --cpu core2
  else skip "optin run/scan" "SDE unset"; fi
}

# ---------------------------------------------------------------- scan group
run_scan() {
  echo "== scan: scan-asm source and binary scans"
  check "scan src: inline asm found" bash -c "$SCAN src $HERE/asm_inline.c | grep -q 'inline-asm x1'"
  check "scan src: clean file has no findings" "$SCAN" src "$HERE/asm_clean.c"
  mkdir -p srcs/crypto/asm; printf '.text\n.globl f\nf: ret\n' > srcs/crypto/asm/x.S
  printf '$code.=".text\\n";\n&call("x");\n' > srcs/crypto/asm/x86-mont.pl
  printf 'fn f(){ unsafe { core::arch::asm!("nop"); } }\n' > srcs/a.rs
  check "scan src: .S, perlasm and Rust asm! found" bash -c "$SCAN src srcs | grep -c . | grep -q '^4$'"
  [ $HAVE_SDE = 1 ] || { skip "scan bin" "SDE unset"; return; }
  swarog_cc core2 "" -O2 -c "$HERE/asm_inline.c" -o ai.o
  check "scan bin: crc32 asm flagged against core2 (SSE4.2)" bash -c "$SCAN bin ai.o --cpu core2 | grep -q 'ext=SSE4 isa=SSE42'"
  $CLANG -O2 -c "$HERE/asm_clean.c" -o ac.o
  check "scan bin: clean file, 0 findings" "$SCAN" bin ac.o --cpu core2
  local I=${GGML_INV:-}  # directory with q_ivb.o / q_native.o (optional)
  if [ -n "$I" ] && [ -f "$I/q_ivb.o" ]; then
    check "scan bin: ggml quants lowered for ivybridge, 0 findings" "$SCAN" bin "$I/q_ivb.o" --cpu ivybridge
    check "scan bin: ggml quants native AVX2 flagged" bash -c "$SCAN bin $I/q_native.o --cpu ivybridge | grep -q 'ext=AVX2'"
  else skip "scan bin ggml" "$I/q_ivb.o missing"; fi
}

for g in $GROUPS_RUN; do
  case $g in
    equiv) run_equiv ;; strip) run_strip ;; neg) run_neg ;; optin) run_optin ;; scan) run_scan ;;
    *) echo "unknown group $g"; exit 2 ;;
  esac
done
echo
echo "checks: $TOTAL, failures: $FAILS, skipped: $SKIPPED${EQUIV_CHECKS:+ (equivalence checks: $EQUIV_CHECKS)}"
[ -n "${SCAN_CHECKS:-}" ] && echo "scan-asm over lowered rung binaries: ${SCAN_CHECKS} binaries, ${SCAN_FAILS:-0} with out-of-target instructions"
[ $FAILS -eq 0 ] && [ "${SCAN_FAILS:-0}" -eq 0 ]
