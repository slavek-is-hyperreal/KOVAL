#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# SWARog test matrix. Prints PASS/FAIL per test and a final tally.
#
# Env:
#   LLVM_BIN  bin dir of the LLVM to test with (see llvm-env.sh; ctest sets it)
#   PLUGIN  path to the plugin          (default: <swarog>/build/SWARogLower-llvm<major>.so)
#   SDE     path to the sde64 binary    (unset/missing: SDE-dependent tests are SKIPPED)
#   CPUINFO file read for the processor's flags instead of /proc/cpuinfo, in the checks that say so
#           (tzcnt/lzcnt controls, fmaspecial on the processor): for testing them
#   WORK    scratch directory           (default: $TMPDIR/swarog-test-$$-work)
#   CLANG OPT LLC TBLGEN LLVM_CONFIG  single-tool overrides (default: from LLVM_BIN, else *-18)
#   GROUPS_RUN  space separated subset of: equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp helpers runtime sse3avx wide512 intext float512 mem512 bf16 asm inline badactor matrix
#   SWAROG_MATRIX_UPDATE=1  the group matrix writes the support matrix instead of checking it
#
# Test groups are data driven. To add a stage, add a group function and one
# line to GROUP_TABLE:
#   name | oracle SDE chip | what it checks
# SDE oracle chips by feature (the chip must HAVE the feature natively):
#   AVX2/BMI/FMA   -hsw (also ADX/MOVBE/LZCNT here; LLVM never emits adcx/adox)  TBM: none (SDE has no TBM; reference oracle)     CRC32/SSE4.2/POPCNT  -nhm     AES/PCLMUL  -wsm
#   SHA            -glm (Goldmont) or -cnl (XED: GOLDMONT/CANNONLAKE decode SHA, SKYLAKE does not)
#   RTM (XED decodes xbegin on HASWELL and later; SDE -hsw: verify at run time)
# A rung is "name|cpu|clang flags|run mode"; run mode is an SDE chip (-ivb,
# -p4p, ...) or "native". Negative tests use expect_error: the build must FAIL
# (non-zero exit), every given regex must appear in the diagnostics, and the
# failure must come from the pass, never from an llc crash ("Cannot select").
# No core dumps, inherited by everything below: 0 does not stop a piped core handler, 1 does. Where the
# hard limit is already 0 (a container) it cannot be raised, and that is fine.
prlimit --pid $$ --core=1:1 2> /dev/null || true
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
. "$HERE/llvm-env.sh"
llvm_env_check || exit 2
SDE=${SDE:-}
export TMPDIR=${TMPDIR:-$ROOT/build/tmp}
mkdir -p "$TMPDIR"
WORK=${WORK:-$TMPDIR/swarog-test-work}
GROUPS_RUN=${GROUPS_RUN:-"equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp helpers runtime sse3avx wide512 intext float512 mem512 bf16 fp16a fp16b amx asm inline badactor x87 matrix"}
mkdir -p "$WORK"; cd "$WORK" || exit 2
[ -f "$PLUGIN" ] || { echo "plugin not found: $PLUGIN"; exit 2; }
HAVE_SDE=0; [ -n "$SDE" ] && [ -x "$SDE" ] && HAVE_SDE=1
SDE32=${SDE32:-${SDE%64}}
sde()   { local chip=$1; shift; timeout 600 "$SDE" "$chip" -- "$@"; }
sde32() { local chip=$1; shift; timeout 600 "$SDE32" "$chip" -- "$@"; }
SDE_DIR=$(dirname "${SDE:-/nonexistent/sde64}")
export SDE_DIR
CHECKISA=$ROOT/tools/check-isa.sh
SCAN=$ROOT/tools/scan-asm.sh
AUTOMAGICON=$ROOT/tools/automagicon/automagicon.py
MATRIX=$ROOT/tools/automagicon/matrix.py

TOTAL=0; FAILS=0; SKIPPED=0
ok()   { TOTAL=$((TOTAL+1)); printf '  %-58s PASS\n' "$1"; }
ok_()  { ok "$1"; }
bad()  { TOTAL=$((TOTAL+1)); FAILS=$((FAILS+1)); printf '  %-58s FAIL %s\n' "$1" "${2:-}"; }
skip() { SKIPPED=$((SKIPPED+1)); printf '  %-58s SKIP (%s)\n' "$1" "$2"; }
check() { local n=$1; shift; if "$@" > "$WORK/last.$$.out" 2>&1; then ok "$n"; else bad "$n" "$(head -c 300 "$WORK/last.$$.out" | tr '\n' ' ')"; fi; }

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

# new_symbols <label> <lowered.o> <src> <clang flags>: the lowered object needs no library
# function that a native build of the same source with the same flags does not need
new_symbols() {
  local label=$1 obj=$2 src=$3 flags=$4
  local nat; nat="native-$(basename "$src" .c)-$(echo "$flags" | cksum | cut -d' ' -f1).o"
  [ "$nat" -nt "$src" ] || $CLANG $flags -c "$src" -o "$nat" 2> "$nat.err"
  check "$label: no new library call" "$HERE/check-new-symbols.sh" "$nat" "$obj"
}

# ---------------------------------------------------------------- equiv group
# group_equiv <name> <src> <frontend flags> <oracle chip> <rung>...
group_equiv() {
  local gname=$1 src=$2 FE=$3 oracle=$4; shift 4
  local RUNGS=("$@")
  # WORK is kept between runs: nothing an earlier run left may be taken for a result of this one
  rm -f "$gname.oracle" "$gname".*.out "$gname".*.o "$gname".*.bin
  # Evidence for the support matrix (tools/automagicon/matrix.py): the rungs of this test and,
  # per rung that ran, its result and what the pass did with every intrinsic of the program.
  # It names the plugin and the source it was made with, so old evidence is never taken.
  local EV="$WORK/evidence/$GROUP.$gname" R
  mkdir -p "$WORK/evidence"
  { printf 'made\t%s\t%s\t%s\n' "$(sha256sum < "$PLUGIN" | cut -d' ' -f1)" "$(basename "$src")" "$(sha256sum < "$src" | cut -d' ' -f1)"
    # the plugin's own path is no part of a configuration: the committed matrix must fit every machine
    for R in "${RUNGS[@]}"; do R=${R//"$PLUGIN"/<plugin>}; printf 'rung\t%s\n' "${R//|/$'\t'}"; done; } > "$EV"
  # a rule may name this test as its oracle only if the program calls its intrinsics
  # (front-end IR, before any LLVM pass, as the pass sees it)
  if $CLANG -O2 $FE -Xclang -disable-llvm-passes -S -emit-llvm "$src" -o "$GROUP.$gname.front.ll" 2> "$GROUP.$gname.front.err"; then
    check "equiv/$gname: calls every intrinsic whose rule names it as oracle" \
      python3 -I "$AUTOMAGICON" cover --llvm "$LLVM_MAJOR" --oracle "$GROUP/$gname" --ir "$GROUP.$gname.front.ll" "$ROOT"/rules/*.automagicon
  else bad "equiv/$gname front end" "$(head -c 200 "$GROUP.$gname.front.err")"; fi
  if [ $HAVE_SDE = 0 ]; then skip "equiv/$gname" "SDE unset"; return; fi
  echo "== equiv/$gname: native oracle under sde $oracle"
  $CLANG -O2 $FE ${ORACLE_FE:-} "$src" -o "$gname.oracle" -lm || { bad "equiv/$gname oracle build"; return; }
  if [ "$oracle" = native ]; then ./"$gname.oracle" > "$gname.oracle.out" 2> "$gname.oracle.err" # this CPU has it
  else sde "$oracle" ./"$gname.oracle" > "$gname.oracle.out" 2> "$gname.oracle.err"; fi || { bad "equiv/$gname oracle run"; return; }
  wc -l < "$gname.oracle.out"
  [ -s "$gname.oracle.out" ] && [ ${#RUNGS[@]} -gt 0 ] || { bad "equiv/$gname: nothing to compare (empty oracle output or no rung)"; return; }
  # the front end must leave intrinsic calls for the pass: a newer clang that folds
  # them (constant operands) or turns them into generic IR would make the group
  # test LLVM instead of SWARog without failing
  local nx; nx=$(grep -c -E 'call .*@llvm\.(x86\.|pdep\.|pext\.|fma\.)' "$GROUP.$gname.front.ll" 2> /dev/null)
  [ "${nx:-0}" -gt 0 ] && ok "equiv/$gname: front end leaves intrinsic calls for the pass ($nx)" ||
    bad "equiv/$gname: no llvm.x86.* (or llvm.fma) call left after the front end (folded or generic)"
  local rungs_used=() name cpu flags mode
  local -A STATUS=() # exit status per rung that was built and run
  for R in "${RUNGS[@]}"; do
    IFS='|' read -r name cpu flags mode <<<"$R"
    local n="$gname.$name"; rungs_used+=("$n")
    # a rung named *lowerall* lowers every table intrinsic even where the CPU has it
    local ENVX=(); [[ $name == *lowerall* ]] && ENVX=(SWAROG_LOWER_ALL=1)
    # a rung named *fmaint* forces the integer f32 FMA helper (default with SSE2: round to odd)
    [[ $name == *fmaint* ]] && ENVX+=(SWAROG_FMA_IMPL=int)
    printf 'env\t%s\t%s\n' "$name" "${ENVX[*]}" >> "$EV"
    mkdir -p "$n.rep"; rm -f "$n.rep"/*.json; ENVX+=("SWAROG_REPORT=$PWD/$n.rep")
    if [[ "$flags" == *-m32* ]]; then
      # 32-bit: no 32-bit libc development files on the host; compile, then
      # link by hand against the 32-bit runtime libraries with our own _start.
      if ! env "${ENVX[@]}" SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin="$PLUGIN" -c "$src" -o "$n.o" 2> "$n.err" ||
         ! $CLANG -m32 -c "$HERE/start32.s" -o start32.o 2>> "$n.err" ||
         ! ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$n.o" start32.o \
              /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$n.bin" 2>> "$n.err"; then
        bad "equiv/$n build"; head -5 "$n.err"; continue
      fi
    elif ! env "${ENVX[@]}" SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin="$PLUGIN" -c "$src" -o "$n.o" 2> "$n.err" ||
         ! $CLANG "$n.o" -o "$n.bin" -lm 2>> "$n.err"; then
      bad "equiv/$n build"; head -5 "$n.err"; continue
    fi
    new_symbols "equiv/$n" "$n.o" "$src" "$flags $FE"
    if [ "$mode" = native ]; then ./"$n.bin" > "$n.out" 2> "$n.rerr"
    elif [[ "$flags" == *-m32* ]]; then sde32 "$mode" ./"$n.bin" > "$n.out" 2> "$n.rerr"
    else sde "$mode" ./"$n.bin" > "$n.out" 2> "$n.rerr"; fi
    STATUS[$n]=$?
    echo "$n: exit=${STATUS[$n]} lines=$(wc -l < "$n.out")"
    # every lowered binary must contain nothing outside the rung's CPU (XED)
    SCAN_CHECKS=$((${SCAN_CHECKS:-0}+1))
    if ! "$SCAN" bin "$n.bin" --cpu "$cpu" > "$n.scan" 2>&1; then
      SCAN_FAILS=$((${SCAN_FAILS:-0}+1)); echo "$n: scan-asm FOUND out-of-target instructions"; tail -3 "$n.scan"
    fi
    # ... and the objdump based level check (independent of XED)
    local lvl=""
    case $cpu in ivybridge) lvl=ivb ;; core2) lvl=core2 ;; x86-64) lvl=x86-64 ;; pentium-m) lvl=pentium-m ;; esac
    if [ -n "$lvl" ]; then
      ISA_CHECKS=$((${ISA_CHECKS:-0}+1))
      if ! "$CHECKISA" "$n.bin" "$lvl" > "$n.isa" 2>&1; then
        ISA_FAILS=$((${ISA_FAILS:-0}+1)); echo "$n: check-isa $lvl FOUND out-of-target instructions"; head -3 "$n.isa"
      fi
      # tzcnt NOTEs (LLVM `rep bsf` idiom) are counted; lzcnt must not occur at all (LLVM never emits it
      # for a target without LZCNT, so any lzcnt would be a lowering or backend bug)
      local nt; nt=$(sed -n 's/^NOTE: \([0-9]*\) tzcnt.*/\1/p' "$n.isa"); TZCNT_NOTES=$((${TZCNT_NOTES:-0}+${nt:-0}))
      local nl; nl=$(objdump -d "$n.bin" | grep -c -w lzcnt); LZCNT_FOUND=$((${LZCNT_FOUND:-0}+nl))
      [ "$nl" -gt 0 ] && echo "$n: $nl lzcnt-encoded instruction(s) on a target without LZCNT"
    fi
  done
  echo
  printf '%-26s' test; for n in "${rungs_used[@]}"; do printf ' %-12s' "${n#$gname.}"; done; echo
  local line c=0 f=0
  local -A DIFF=() # rungs for which the table already shows a failure
  # the table says which lines of the oracle a rung lacks; the verdict below compares everything
  while IFS= read -r line || [ -n "$line" ]; do
    printf '%-26s' "${line%% *}"
    for n in "${rungs_used[@]}"; do
      c=$((c+1))
      if [ -s "$n.out" ] && grep -q -x -F -- "$line" "$n.out"; then printf ' %-12s' PASS
      else
        if [ -s "$n.out" ]; then printf ' %-12s' FAIL; else printf ' %-12s' "-"; fi
        f=$((f+1)); DIFF[$n]=1
      fi
    done; echo
  done < "$gname.oracle.out"
  echo "equiv/$gname checks: $c, failures: $f"
  for n in "${rungs_used[@]}"; do
    # passed: built, exit status 0 as the oracle, and exactly the output of the oracle
    name=${n#"$gname."}
    local verdict=fail
    if [ "${STATUS[$n]:-}" = 0 ] && cmp -s "$gname.oracle.out" "$n.out"; then verdict=pass
    elif [ -n "${STATUS[$n]:-}" ] && [ -z "${DIFF[$n]:-}" ]; then
      bad "equiv/$n differs" "exit status ${STATUS[$n]}, or output the oracle does not have"
    fi
    printf 'result\t%s\t%s\n' "$name" "$verdict" >> "$EV"
    cat "$n.rep"/*.json 2> /dev/null | grep -o '"intrinsic":"[^"]*","action":"[^"]*"' | sort -u |
      sed "s/^\"intrinsic\":\"\(.*\)\",\"action\":\"\(.*\)\"\$/call\t$name\t\1\t\2/" >> "$EV"
  done
  TOTAL=$((TOTAL+c)); FAILS=$((FAILS+f)); EQUIV_CHECKS=$((${EQUIV_CHECKS:-0}+c))
}

run_equiv() {
  group_equiv avx2 "$HERE/swarog_equiv.c" "-mavx2 -mfma -mf16c -Wall -Wno-unused-function" -hsw \
    "ivb-O2|ivybridge|-O2|-ivb" \
    "ivb-O0|ivybridge|-O0|-ivb" \
    "ivb-native|ivybridge|-O2|native" \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" \
    "x86-64-O2|x86-64|-O2|-p4p" \
    "x86-64-O0|x86-64|-O0|-p4p" \
    "pentium-m-m32|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|-p4" \
    "pentium-m-m32-nat|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|native"
  # vpternlog (all immediates, all widths) and the AVX-512 shifts by an immediate
  group_equiv avx512logic "$HERE/avx512logic_equiv.c" "-mavx512f -mavx512bw -mavx512vl -Wall -Wno-unused-function" -skx \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|native" \
    "ivb-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw"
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
    new_symbols "strip/$cpu" "strip-$cpu.o" "$HERE/feat_strip.c" "-O2 $ALLF $extra"
    if [ $HAVE_SDE = 1 ]; then check "strip/$cpu scan-asm" "$SCAN" bin "strip-$cpu.o" --cpu "$cpu"
    else skip "strip/$cpu scan-asm" "SDE unset"; fi
  done
  # control: without the pass the same flags DO use those instructions
  $CLANG -O2 $ALLF -c "$HERE/feat_strip.c" -o strip-native.o
  "$CHECKISA" strip-native.o core2 > /dev/null 2>&1; local rc=$?  # 1: findings; 0: clean; 2: not checked
  if [ $rc = 1 ]; then ok "strip/control (native build is detected as out-of-target)"
  else bad "strip/control (native must contain core2-foreign insns)" "check-isa exit $rc"; fi
  # explicit feature list instead of a CPU name: only +sse2 -> no SSE3+ at all
  SWAROG_TARGET_FEATURES="+sse2,+cx8,+fxsr,+mmx,+x87" swarog_cc "" "" -O2 $ALLF -c "$HERE/feat_strip.c" -o strip-feat.o 2> strip-feat.err
  check "strip/explicit features build" test -s strip-feat.o
  check "strip/explicit features check-isa (x86-64)" "$CHECKISA" strip-feat.o x86-64
  # attributes are exactly the target set
  $CLANG -O2 $ALLF -S -emit-llvm "$HERE/feat_strip.c" -o strip.ll
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower strip.ll -S -o strip.core2.ll 2> /dev/null
  check "strip/attributes exactly core2" bash -c "! grep -q -E '\\+(avx|sse4|bmi|aes|popcnt|lzcnt|movbe|fma)' strip.core2.ll && grep -q 'target-cpu\"=\"core2\"' strip.core2.ll && grep -q '+ssse3' strip.core2.ll"
}

# ---------------------------------------------------------------- neg group
run_neg() {
  echo "== neg: hard errors / opt-ins, all reported in one run"
  local F="-mrdrnd -mrdseed -mrtm -mclflushopt -mclwb -O2"
  # freestanding: no operating system to ask, so rdrand stays an error (hosted: group runtime)
  expect_error neg-default core2 "" "$F -ffreestanding" "$HERE/neg_hard.c" \
    "cannot lower llvm.x86.rdrand.32 in function .*hardware entropy.*freestanding.*\(target core2\)" \
    "cannot lower llvm.x86.rdseed.32 in function " \
    "in function use_rdrand \\(via _rdrand32_step\\)" \
    "in function use_rdrand_b \\(via _rdrand32_step\\)" \
    "cannot lower llvm.x86.xbegin in function .*-swarog-allow=rtm-abort" \
    "cannot lower llvm.x86.clflushopt in function .*-swarog-allow=clflush-nop" \
    "cannot lower llvm.x86.clwb in function "
  # opt-ins do not cover RDRAND/RDSEED: still fails, and says so
  expect_error neg-allow-not-enough core2 "rtm-abort,clflush-nop" "$F -ffreestanding" "$HERE/neg_hard.c" \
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
  # stage 2 lowers CRC32C: this must now BUILD for core2 (it was a hard error in stage 1)
  cat > neg_crc.c <<'EOS'
#include <immintrin.h>
unsigned f_crc(unsigned c, unsigned v) { return _mm_crc32_u32(c, v); }
EOS
  check "neg/crc32 now lowered (core2 builds)" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -msse4.2 -O2 -c neg_crc.c -o neg_crc.o"
  # rdtscp: hard error unless the opt-in is given; never silently kept
  expect_error neg-rdtscp-core2 core2 "" "-O2 -ffreestanding" "$HERE/neg_rdtscp.c" \
    "cannot lower llvm.x86.rdtscp in function f_rdtscp.*freestanding.*\(target core2\)"
  expect_error neg-rdtscp-pentium-m pentium-m "" "-O2 -m32 -ffreestanding" "$HERE/neg_rdtscp.c" \
    "cannot lower llvm.x86.rdtscp in function f_rdtscp.*\(target pentium-m\)"
  check "neg/rdtscp stays native on nehalem" bash -c "SWAROG_TARGET_CPU=nehalem $CLANG -fpass-plugin=$PLUGIN -O2 -c $HERE/neg_rdtscp.c -o neg_rdtscp_nhm.o && objdump -d neg_rdtscp_nhm.o | grep -q rdtscp"
  # formerly report_fatal_error (stack dump): now the normal per-function diagnostic
  cat > neg_fatal.c <<'EOS'
#include <immintrin.h>
__m256i f_cvt(__m256 a) { return _mm256_cvtps_epi32(a); }
EOS
  expect_error neg-cvtps2dq-pentium3 pentium3 "" "-mavx -O2 -m32 -ffreestanding" neg_fatal.c \
    "cannot lower llvm.x86.avx.cvt.ps2dq.256 in function f_cvt.*: the lowering of cvtps2dq needs SSE2.*\(target pentium3\)"
  cat > neg_ph.c <<'EOS'
#include <immintrin.h>
__m128i f_ph(__m128 a) { return _mm_cvtps_ph(a, 4); }
EOS
  expect_error neg-vcvtps2ph-mxcsr-i586 i586 "" "-mf16c -O2 -m32 -ffreestanding -D__MM_MALLOC_H" neg_ph.c \
    "cannot lower llvm.x86.vcvtps2ph.128 in function f_ph.*: vcvtps2ph imm8 bit 2 .*needs MXCSR"
  # pcmpstr: an imm8 mode that is not implemented names the mode
  expect_error neg-pcmpstr-reserved core2 "" "-msse4.2 -O2" "$HERE/neg_pcmp_reserved.c" \
    "cannot lower llvm.x86.sse42.pcmpistri128 in function f_reserved.*imm8 bit 7 is reserved \(mode 0x8[cC] is not implemented\)"
}

# ---------------------------------------------------------------- optin group
run_optin() {
  echo "== optin: -swarog-allow=rtm-abort,clflush-nop"
  if ! swarog_cc core2 "rtm-abort,clflush-nop" -O2 -mrtm -mclflushopt -mclwb "$HERE/optin_run.c" -o optin.bin 2> optin.err; then
    bad "optin build" "$(head -c 200 optin.err)"; return; fi
  check "optin warnings name the function" bash -c "grep -q \"warning: opt-in 'rtm-abort': lowering llvm.x86.xbegin in function\" optin.err && grep -q \"opt-in 'clflush-nop': lowering llvm.x86.clflushopt in function\" optin.err"
  check "optin binary has no xbegin/clflushopt/clwb" bash -c "! objdump -d optin.bin | grep -q -E 'xbegin|xend|xtest|clflushopt|clwb'"
  check "optin binary uses clflush (target core2 has it)" bash -c "objdump -d optin.bin | grep -q 'clflush'"
  # cldemote is a hint: dropped without an opt-in and without a warning
  printf '#include <immintrin.h>\nvoid f(const void *p) { _cldemote(p); }\n' > hint.c
  check "optin/cldemote needs none: dropped for core2, no warning" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -O2 -mcldemote -c hint.c -o hint.o 2> hint.err && ! test -s hint.err && ! objdump -d hint.o | grep -q cldemote"
  check "optin/cldemote control: the native build has the instruction" bash -c "$CLANG -O2 -mcldemote -c hint.c -o hint-native.o && objdump -d hint-native.o | grep -q cldemote"
  # report (SWAROG_REPORT=<dir>): one JSON file per module, -O0 and -O2
  for o in O0 O2; do
    rm -rf "rep.$o"; mkdir -p "rep.$o"
    SWAROG_REPORT="$PWD/rep.$o" swarog_cc core2 "rtm-abort,clflush-nop" -$o -mrtm -mclflushopt -mclwb -c "$HERE/optin_run.c" -o "optin.$o.o" 2> /dev/null
    check "report -$o: one JSON file, opt-ins and lowered calls listed" python3 -I -c '
import json, glob, sys
fs = glob.glob(sys.argv[1] + "/*.json"); assert len(fs) == 1, fs
d = json.load(open(fs[0]))
assert d["schema"] == 1 and d["target_cpu"] == "core2" and d["allow"] == ["clflush-nop", "rtm-abort"], d
assert d["llvm"].split(".")[0] == sys.argv[2], d["llvm"]
acts = {(i["intrinsic"], i["action"]) for f in d["functions"] for i in f["intrinsics"]}
assert ("llvm.x86.xbegin", "lowered-optin:rtm-abort") in acts, acts
assert ("llvm.x86.clflushopt", "lowered-optin:clflush-nop") in acts, acts
assert all(i["count"] >= 1 for f in d["functions"] for i in f["intrinsics"])
' "$PWD/rep.$o" "$LLVM_MAJOR"
  done
  rm -rf rep.bad; printf x > rep.bad
  check "report into a non-directory is a hard error" bash -c "! SWAROG_REPORT=$PWD/rep.bad SWAROG_TARGET_CPU=core2 SWAROG_ALLOW=rtm-abort,clflush-nop $CLANG -fpass-plugin=$PLUGIN -O2 -mrtm -mclflushopt -mclwb -c $HERE/optin_run.c -o /dev/null 2> rep.err && grep -q 'cannot write the report' rep.err"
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
  $CLANG -O2 -c "$HERE/asm_inline.c" -o ai.o # by clang alone: the pass replaces such a block
  check "scan bin: crc32 asm flagged against core2 (SSE4.2)" bash -c "$SCAN bin ai.o --cpu core2 | grep -q 'ext=SSE4 isa=SSE42'"
  $CLANG -O2 -c "$HERE/asm_clean.c" -o ac.o
  check "scan bin: clean file, 0 findings" "$SCAN" bin ac.o --cpu core2
  local I=${GGML_INV:-}  # directory with q_ivb.o / q_native.o (optional)
  if [ -n "$I" ] && [ -f "$I/q_ivb.o" ]; then
    check "scan bin: ggml quants lowered for ivybridge, 0 findings" "$SCAN" bin "$I/q_ivb.o" --cpu ivybridge
    check "scan bin: ggml quants native AVX2 flagged" bash -c "$SCAN bin $I/q_native.o --cpu ivybridge | grep -q 'ext=AVX2'"
  else skip "scan bin ggml" "$I/q_ivb.o missing"; fi
}

# ---------------------------------------------------------------- sse4 group
# Stage 2: SSE4.2 (CRC32C, pcmp[ei]str*) and SSE4.1 for targets without them.
run_sse4() {
  local FE="-msse4.2 -Wall -Wno-unused-function -Wno-unused-parameter -Wno-unused-variable"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local RUNGS=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "core2-native|core2|-O2|native"
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|-p4p"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O2 $M32|native")
  group_equiv crc32 "$HERE/sse42_crc32_equiv.c" "$FE" -nhm "${RUNGS[@]}"
  if [ $HAVE_SDE = 1 ]; then
    local f ok=1 n=0
    for f in crc32.oracle.out crc32.*.out; do
      [ -s "$f" ] || continue
      case $f in crc32.*.oracle.out) continue ;; esac
      n=$((n+1))
      grep -q '^crc32c_123456789 00000000e3069283$' "$f" && grep -q '^crc32c_zero32 000000008a9136aa$' "$f" &&
      grep -q '^crc32c_ones32 0000000062a8ab43$' "$f" && grep -q '^crc32c_up32 0000000046dd794e$' "$f" &&
      grep -q '^crc32c_down32 00000000113fdb5c$' "$f" && grep -q '^crc32c_empty 0000000000000000$' "$f" &&
      grep -q '^crc32_wide_agrees 0000000000000001$' "$f" || { ok=0; echo "  known CRC-32C vectors wrong in $f"; }
    done
    [ $ok = 1 ] && ok_ "crc32/published CRC-32C check values in oracle and $((n-1)) rungs" || bad "crc32/published CRC-32C check values"
  fi
  group_equiv pcmpstr "$HERE/sse42_pcmpstr_equiv.c" "$FE" -nhm "${RUNGS[@]}"
  group_equiv sse41 "$HERE/sse41_equiv.c" "$FE" -nhm "${RUNGS[@]}"
}

# ---------------------------------------------------------------- bmi group
# Stage 3: BMI1/BMI2/TBM and the generic-IR bit manipulation intrinsics.
# Oracle: native instructions on SDE Haswell (BMI1, BMI2, LZCNT, MOVBE, POPCNT, MULX; LLVM does
# not emit adcx/adox, so ADC/SBB need no ADX chip). TBM: SDE has no TBM, the oracle is a reference
# implementation (see tbm_equiv.c), itself checked against the real BMI1 BEXTR.
run_bmi() {
  local B="$WORK/bmi"; mkdir -p "$B"
  local FE="-mbmi -mbmi2 -mlzcnt -mpopcnt -mmovbe -madx -Wall -Wno-unused-function"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local R64=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "core2-native|core2|-O2|native"
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|-p4p"
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-O0|ivybridge|-O0|-ivb" "ivb-native|ivybridge|-O2|native"
    "hsw-lowerall|haswell|-O2|-hsw")
  local R32=("pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|-p4"
    "pentium-m-m32-nat|pentium-m|-O2 $M32|native")
  group_equiv bmi32 "$HERE/bmi_equiv.c" "$FE -DBW=32" -hsw "${R64[@]}" "${R32[@]}"
  group_equiv bmi64 "$HERE/bmi_equiv.c" "$FE -DBW=64" -hsw "${R64[@]}"
  local TFE="-mtbm -Wall -Wno-unused-function"
  ORACLE_FE="-DTBM_ORACLE -mbmi -mno-tbm" group_equiv tbm32 "$HERE/tbm_equiv.c" "$TFE -DBW=32" -hsw "${R64[@]}" "${R32[@]}"
  ORACLE_FE="-DTBM_ORACLE -mbmi -mno-tbm" group_equiv tbm64 "$HERE/tbm_equiv.c" "$TFE -DBW=64" -hsw "${R64[@]}"
  if [ $HAVE_SDE = 1 ]; then
    local w
    for w in 32 64; do
      check "tbm$w/reference anchored: known vectors and BMI1 BEXTR hardware agree (oracle)" bash -c "grep -q '^known_vectors 0000000000000001\$' tbm$w.oracle.out && grep -q '^ref_matches_bmi1_bextr 0000000000000001\$' tbm$w.oracle.out && grep -q '^bextri${w}_equals_ref 0000000000000001\$' tbm$w.oracle.out"
    done
    # SDE has no TBM: the documented reason for the reference oracle (control: it must keep failing)
    $CLANG -O1 -mtbm -DBW=32 -DITERS=10 "$HERE/tbm_equiv.c" -o "$B/tbm_native.bin" 2> /dev/null
    check "tbm/SDE does not decode TBM (reference oracle is necessary)" bash -c "! '$SDE' -hsw -- $B/tbm_native.bin > /dev/null 2>&1 && '$SDE' -hsw -- $B/tbm_native.bin 2>&1 | grep -q 'Instruction bytes are: 8f '"
  fi
  # ---- inventory: exactly these intrinsics survive the front end as llvm.x86.*
  # per LLVM version: LLVM 23 removed llvm.x86.bmi.pdep/pext; clang 23 emits the
  # generic llvm.pdep/llvm.pext instead (lowered by the pass to the same helper)
  local EXP EXPG=""
  if [ "$LLVM_MAJOR" -ge 23 ]; then
    EXP="llvm.x86.addcarry.32 llvm.x86.addcarry.64 llvm.x86.bmi.bextr.32 llvm.x86.bmi.bextr.64 llvm.x86.bmi.bzhi.32 llvm.x86.bmi.bzhi.64 llvm.x86.subborrow.32 llvm.x86.subborrow.64 llvm.x86.tbm.bextri.u32 llvm.x86.tbm.bextri.u64"
    EXPG="llvm.pdep.i32 llvm.pdep.i64 llvm.pext.i32 llvm.pext.i64"
  else
    EXP="llvm.x86.addcarry.32 llvm.x86.addcarry.64 llvm.x86.bmi.bextr.32 llvm.x86.bmi.bextr.64 llvm.x86.bmi.bzhi.32 llvm.x86.bmi.bzhi.64 llvm.x86.bmi.pdep.32 llvm.x86.bmi.pdep.64 llvm.x86.bmi.pext.32 llvm.x86.bmi.pext.64 llvm.x86.subborrow.32 llvm.x86.subborrow.64 llvm.x86.tbm.bextri.u32 llvm.x86.tbm.bextri.u64"
  fi
  local NEXP; NEXP=$(echo $EXP | wc -w)
  local AF="-mbmi -mbmi2 -mlzcnt -mpopcnt -mtbm -madx -mmovbe -msse4.2" o
  for o in O0 O2; do
    $CLANG -$o $AF -S -emit-llvm "$HERE/bmi_inventory.c" -o "$B/inv.$o.ll"
    local got; got=$(grep -o 'llvm\.x86\.[A-Za-z0-9_.]*' "$B/inv.$o.ll" | sort -u | tr '\n' ' ')
    [ "$got" = "$EXP " ] && ok "inventory/-$o: remaining llvm.x86.* are exactly the $NEXP expected" || bad "inventory/-$o: llvm.x86.* set differs" "$got"
    if [ -n "$EXPG" ]; then
      got=$(grep -o -E 'llvm\.(pdep|pext)\.i[0-9]+' "$B/inv.$o.ll" | sort -u | tr '\n' ' ')
      [ "$got" = "$EXPG " ] && ok "inventory/-$o: generic llvm.pdep/pext (LLVM $LLVM_MAJOR) are exactly the 4 expected" || bad "inventory/-$o: generic pdep/pext set differs" "$got"
    fi
  done
  # ... and every one of them is lowered on every rung CPU (and kept native where the CPU has it)
  local c lvl
  for c in core2:core2 x86-64:x86-64 ivybridge:ivb pentium-m:pentium-m; do
    local cpu=${c%%:*} lvl=${c##*:} extra="" nm
    [ $cpu = pentium-m ] && extra="-m32 -ffreestanding"
    for o in O0 O2; do
      nm="inv-$cpu-$o"
      if ! swarog_cc $cpu "" -$o $AF $extra -S -emit-llvm "$HERE/bmi_inventory.c" -o "$B/$nm.ll" 2> "$B/$nm.err"; then bad "inventory/$cpu -$o build" "$(head -c 200 $B/$nm.err)"; continue; fi
      check "inventory/$cpu -$o: only addcarry/subborrow (adc/sbb, no feature) left as llvm.x86.*" bash -c "! grep -o 'llvm\\.x86\\.[A-Za-z0-9_.]*' $B/$nm.ll | grep -v -E 'llvm\\.x86\\.(addcarry|subborrow)'"
      [ -n "$EXPG" ] && check "inventory/$cpu -$o: no generic llvm.pdep/pext left (lowered, LLVM $LLVM_MAJOR)" bash -c "! grep -q -E 'call .*@llvm\\.(pdep|pext)\\.' $B/$nm.ll"
      swarog_cc $cpu "" -$o $AF $extra -c "$HERE/bmi_inventory.c" -o "$B/$nm.o"
      check "inventory/$cpu -$o: check-isa ($lvl)" "$CHECKISA" "$B/$nm.o" "$lvl"
      new_symbols "inventory/$cpu -$o" "$B/$nm.o" "$HERE/bmi_inventory.c" "-$o $AF $extra"
      [ $HAVE_SDE = 1 ] && check "inventory/$cpu -$o: scan-asm" "$SCAN" bin "$B/$nm.o" --cpu "$cpu" || true
    done
  done
  # a target that has the feature keeps the instruction native
  swarog_cc haswell "" -O2 $AF -c "$HERE/bmi_inventory.c" -o "$B/inv-hsw.o"
  check "inventory/haswell keeps bextr/bzhi/pdep/pext/mulx native" bash -c "for m in bextr bzhi pdep pext mulx; do objdump -d $B/inv-hsw.o | grep -q -w \$m || exit 1; done"
  swarog_cc bdver2 "" -O2 $AF -c "$HERE/bmi_inventory.c" -o "$B/inv-pd.o"
  check "inventory/bdver2 (Piledriver, TBM) keeps TBM bextr (immediate form) native" bash -c "objdump -d $B/inv-pd.o | grep -q -E 'bextr +\\\$0x'"
  swarog_cc znver1 "" -O2 $AF -c "$HERE/bmi_inventory.c" -o "$B/inv-zn.o"
  check "inventory/znver1 (no TBM) lowers bextri: no immediate bextr" bash -c "! objdump -d $B/inv-zn.o | grep -q -E 'bextr +\\\$0x'"
  # addcarry/subborrow need no feature: adc/sbb exist everywhere (core2 and pentium-m build above)
  check "inventory/core2: addcarry/subborrow become adc/sbb" bash -c "objdump -d $B/inv-core2-O2.o | grep -q -w adc && objdump -d $B/inv-core2-O2.o | grep -q -w sbb"
  # IR written for an older LLVM (rustc bitcode, hand-written .ll): llvm.x86.bmi.pdep/pext
  # are real intrinsics up to 22 and auto-upgraded to generic llvm.pdep/pext by LLVM 23;
  # either way the pass must lower them to the helper on a target without BMI2
  cat > "$B/au_pdep.ll" <<'EOS'
target triple = "x86_64-unknown-linux-gnu"
declare i64 @llvm.x86.bmi.pdep.64(i64, i64)
declare i32 @llvm.x86.bmi.pext.32(i32, i32)
define i64 @f(i64 %a, i64 %m, i32 %b, i32 %n) #0 {
  %x = call i64 @llvm.x86.bmi.pdep.64(i64 %a, i64 %m)
  %y = call i32 @llvm.x86.bmi.pext.32(i32 %b, i32 %n)
  %z = zext i32 %y to i64
  %r = xor i64 %x, %z
  ret i64 %r
}
attributes #0 = { "target-cpu"="haswell" "target-features"="+bmi,+bmi2" }
EOS
  check "pdep/pext: old-style llvm.x86.bmi.pdep/pext IR lowered to the helper on core2 (LLVM $LLVM_MAJOR)" bash -c "SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower $B/au_pdep.ll -S -o $B/au_pdep.core2.ll && grep -q 'call i64 @swarog.pdep.i64' $B/au_pdep.core2.ll && grep -q 'call i32 @swarog.pext.i32' $B/au_pdep.core2.ll && ! grep -q -E 'call .*@llvm\\.(pdep|pext|x86\\.bmi)' $B/au_pdep.core2.ll"
  # a name removed in LLVM 19 (AVX512ER) is no intrinsic there: refused even on an AVX512F
  # target (it would otherwise reach llc as an unknown llvm.* function)
  cat > "$B/au_rcp28.ll" <<'EOS'
target triple = "x86_64-unknown-linux-gnu"
declare <16 x float> @llvm.x86.avx512.rcp28.ps(<16 x float>, <16 x float>, i16, i32)
define <16 x float> @g(<16 x float> %a) {
  %r = call <16 x float> @llvm.x86.avx512.rcp28.ps(<16 x float> %a, <16 x float> %a, i16 -1, i32 4)
  ret <16 x float> %r
}
EOS
  local RCP_EXP="target lacks avx512er"
  [ "$LLVM_MAJOR" -ge 19 ] && RCP_EXP="not an intrinsic of LLVM $LLVM_MAJOR"
  check "removed intrinsic: avx512.rcp28.ps on skylake-avx512 refused ($RCP_EXP)" bash -c "! SWAROG_TARGET_CPU=skylake-avx512 $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower $B/au_rcp28.ll -o /dev/null 2> $B/au_rcp28.err && grep -q 'cannot lower llvm.x86.avx512.rcp28.ps in function g: $RCP_EXP' $B/au_rcp28.err"
  # pdep/pext: constant mask is unrolled (no helper), runtime mask uses the helper loop
  cat > "$B/pdep_const.c" <<'EOS'
#include <immintrin.h>
unsigned long long f_const(unsigned long long x) { return _pdep_u64(x, 0x00FF00FF00FF00FFull) ^ _pext_u64(x, 0xF0F0F0F0F0F0F0F0ull); }
unsigned long long f_run(unsigned long long x, unsigned long long m) { return _pdep_u64(x, m); }
EOS
  swarog_cc core2 "" -O2 -mbmi2 -c "$B/pdep_const.c" -o "$B/pdep_const.o"
  check "pdep/pext: constant mask is unrolled (no call, no jmp in f_const)" bash -c "! objdump -dr $B/pdep_const.o | awk '/<f_const>:/{f=1;next} /^\$/{f=0} f' | grep -q -E 'call|jmp|swarog'"
  check "pdep/pext: runtime mask goes through the helper" bash -c "objdump -dr $B/pdep_const.o | awk '/<f_run>:/{f=1;next} /^\$/{f=0} f' | grep -q swarog"
  # LLVM 18..22 have no generic llvm.pdep/llvm.pext (that is why the helper exists);
  # LLVM 23 added them. SWARog keeps its own helper on every version (constant-mask
  # unrolling and the same code on all majors); see docs/llvm-versions.md.
  if [ "$LLVM_MAJOR" -ge 23 ]; then
    check "pdep/pext: LLVM $LLVM_MAJOR has generic llvm.pdep / llvm.pext (helper kept)" bash -c "grep -q -E 'int_pdep\\b' $LLVM_INC/llvm/IR/Intrinsics.td && grep -q -E 'int_pext\\b' $LLVM_INC/llvm/IR/Intrinsics.td"
  else
    check "pdep/pext: LLVM $LLVM_MAJOR has no generic llvm.pdep / llvm.pext intrinsic" bash -c "! grep -q -E 'int_(pdep|pext)\\b' $LLVM_INC/llvm/IR/Intrinsics.td"
  fi
}

# ---------------------------------------------------------------- feat group
# Mitigation and mode features must survive the target rewrite.
run_feat() {
  echo "== feat: mitigation / mode features preserved by the rewrite"
  local B="$WORK/feat"; mkdir -p "$B"
  # debug info (LLVM 19+ keeps it as debug records, not dbg.value calls): lowering a -g
  # module must give IR that passes the verifier (call sites keep their !dbg locations)
  local g
  for g in feat_strip.c:"-msse4.2 -mbmi -mbmi2 -mavx2 -mfma -maes -mpopcnt -mlzcnt -mmovbe -mpclmul -mf16c" \
           bmi_inventory.c:"-mbmi -mbmi2 -mlzcnt -mpopcnt -mtbm -madx -mmovbe -msse4.2" \
           crypto_inventory_a.c:"-maes -mpclmul -msse4.1"; do
    local src=${g%%:*} fl=${g#*:}
    if $CLANG -g -O2 $fl -S -emit-llvm "$HERE/$src" -o "$B/dbg.${src%.c}.ll" 2> "$B/dbg.err"; then
      check "feat/debug info: ${src%.c} -g -O2 lowered for core2 passes the verifier" bash -c "SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin=$PLUGIN -passes='swarog-lower,verify' $B/dbg.${src%.c}.ll -S -o $B/dbg.${src%.c}.core2.ll && grep -q '!dbg' $B/dbg.${src%.c}.core2.ll && ! grep -q -E 'call .*@llvm\\.x86\\.(sse4[12]|bmi|tbm|aesni|pclmul|avx)' $B/dbg.${src%.c}.core2.ll"
    else bad "feat/debug info: ${src%.c} frontend" "$(head -c 200 $B/dbg.err)"; fi
  done
  # retpoline + SLS
  $CLANG -O2 -msse4.2 -mretpoline -mharden-sls=all -S -emit-llvm "$HERE/feat_mode.c" -o "$B/rp.ll"
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/rp.ll" -S -o "$B/rp.core2.ll" 2> "$B/rp.err"
  local f
  for f in retpoline-indirect-calls retpoline-indirect-branches harden-sls-ret harden-sls-ijmp; do
    check "feat/retpoline+sls: +$f kept (core2)" grep -q "+$f" "$B/rp.core2.ll"; done
  check "feat/retpoline+sls: no SSE4 / crc32 / popcnt added back or kept" bash -c "! grep -q -E '\\+(sse4|crc32|popcnt)' $B/rp.core2.ll"
  check "feat/retpoline+sls: target-cpu core2" grep -q 'target-cpu"="core2"' "$B/rp.core2.ll"
  swarog_cc core2 "" -O2 -msse4.2 -mretpoline -mharden-sls=all -c "$HERE/feat_mode.c" -o "$B/rp.o"
  check "feat/retpoline+sls: object still calls the retpoline thunk (no raw indirect call)" bash -c "objdump -dr $B/rp.o | grep -q __llvm_retpoline && ! objdump -d -M intel $B/rp.o | grep -E 'call +(r[a-z0-9]+|QWORD)' "
  check "feat/retpoline+sls: object is clean for core2" "$CHECKISA" "$B/rp.o" core2
  # LVI
  $CLANG -O2 -msse4.2 -mlvi-hardening -S -emit-llvm "$HERE/feat_mode.c" -o "$B/lvi.ll"
  SWAROG_TARGET_CPU=x86-64 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/lvi.ll" -S -o "$B/lvi.x64.ll" 2> /dev/null
  check "feat/lvi: +lvi-cfi +lvi-load-hardening kept (x86-64)" bash -c "grep -q '+lvi-cfi' $B/lvi.x64.ll && grep -q '+lvi-load-hardening' $B/lvi.x64.ll"
  swarog_cc x86-64 "" -O2 -msse4.2 -mlvi-hardening -c "$HERE/feat_mode.c" -o "$B/lvi.o"
  check "feat/lvi: object still contains the LFENCE hardening" bash -c "objdump -d $B/lvi.o | grep -q lfence"
  # soft-float
  $CLANG -O2 -Xclang -target-feature -Xclang +soft-float -ffreestanding -S -emit-llvm "$HERE/feat_nosse.c" -o "$B/sf.ll"
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/sf.ll" -S -o "$B/sf.core2.ll" 2> /dev/null
  check "feat/soft-float: +soft-float preserved" grep -q '+soft-float' "$B/sf.core2.ll"
  # -mno-sse
  $CLANG -O2 -ffreestanding -mno-sse -S -emit-llvm "$HERE/feat_nosse.c" -o "$B/nosse.ll"
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/nosse.ll" -S -o "$B/nosse.core2.ll" 2> /dev/null
  check "feat/no-sse: negations kept (-sse -sse2 -avx ...), no +sse" bash -c "grep -q -- ',-sse,' $B/nosse.core2.ll && grep -q -- '-sse2' $B/nosse.core2.ll && ! grep -q -E '\\+(sse|ssse3|sse2)\\b' $B/nosse.core2.ll"
  swarog_cc core2 "" -O2 -ffreestanding -mno-sse -c "$HERE/feat_nosse.c" -o "$B/nosse.o"
  check "feat/no-sse: object has no xmm register use on core2" bash -c "! objdump -d $B/nosse.o | grep -q xmm"
  swarog_cc x86-64 "" -O2 -ffreestanding -mno-sse -c "$HERE/feat_nosse.c" -o "$B/nosse64.o"
  check "feat/no-sse: object has no xmm register use on x86-64" bash -c "! objdump -d $B/nosse64.o | grep -q xmm"
  # control: the same source WITHOUT -mno-sse does use SSE (the check can fail)
  swarog_cc core2 "" -O2 -ffreestanding -c "$HERE/feat_nosse.c" -o "$B/sse.o"
  check "feat/no-sse control: without -mno-sse the loop is vectorized (xmm)" bash -c "objdump -d $B/sse.o | grep -q xmm"
  # never add an ISA feature the target lacks: a plain function stays plain, a function
  # compiled with -mavx2 for an SSE2 target loses every AVX feature
  $CLANG -O2 -mavx2 -S -emit-llvm "$HERE/feat_nosse.c" -o "$B/avx.ll"
  SWAROG_TARGET_CPU=x86-64 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/avx.ll" -S -o "$B/avx.x64.ll" 2> /dev/null
  check "feat/never-add: -mavx2 function on x86-64 has only baseline features" bash -c "! grep -q -E '\\+(avx|ssse3|sse4|popcnt|bmi|fma)' $B/avx.x64.ll && grep -q '+sse2' $B/avx.x64.ll"
  # explicit feature list: the same rules apply with a synthetic target
  SWAROG_TARGET_FEATURES="+sse2,+cx8,+fxsr,+mmx,+x87" SWAROG_TARGET_CPU= $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/rp.ll" -S -o "$B/rp.feat.ll" 2> /dev/null
  check "feat/explicit-features: retpoline kept, sse3+ dropped" bash -c "grep -q '+retpoline-indirect-calls' $B/rp.feat.ll && ! grep -q -E '\\+(sse3|ssse3|sse4)' $B/rp.feat.ll"
}

# ---------------------------------------------------------------- tzcnt group
# The controls run hand-written tzcnt/lzcnt on an SDE chip that lacks it and want BSF/BSR. SDE 10.17 hands these
# bytes to the processor when the processor has the instruction, whatever chip it plays; only the processor's own
# flags (bmi1 for tzcnt, abm for lzcnt) may excuse that. CPUINFO stands in for /proc/cpuinfo in a self-test.
# control_verdict <output> <host flag> <regex: native result> <regex: BSF/BSR result>: prints pass, skip or fail
control_verdict() {
  if grep -q -E -- "$3" <<<"$1"; then
    if grep -m1 '^flags' "${CPUINFO:-/proc/cpuinfo}" | grep -q -w -- "$2"; then echo skip; else echo fail; fi
  elif grep -q -E -- "$4" <<<"$1"; then echo pass
  else echo fail; fi
}
# sde_control <name> <chip> <binary> <host flag> <native regex> <BSF/BSR regex>
sde_control() {
  local out rc
  out=$("$SDE" "$2" -- "$3" 2>&1); rc=$?
  [ $rc = 0 ] || { bad "$1" "exit status $rc: $(head -c 200 <<<"$out")"; return; }
  case $(control_verdict "$out" "$4" "$5" "$6") in
    pass) ok "$1" ;;
    skip) skip "$1" "could not be made: this processor has $4 and SDE $2 runs the instruction on it" ;;
    *) bad "$1" "processor flag $4 does not explain: $(head -c 200 <<<"$out")" ;;
  esac
}
TZ_NATIVE='^my_tzcnt\(0\)=32 my_tzcnt\(8\)=3$' TZ_BSF='^my_tzcnt\(0\)=[0-9]+ my_tzcnt\(8\)=3$'
LZ_NATIVE='^my_lzcnt\(8\)=28 my_lzcnt\(0\)=32$' LZ_BSR='^my_lzcnt\(8\)=3 my_lzcnt\(0\)=other$'
# the verdict itself, with made-up processors: needs no SDE
control_selftest() {
  printf 'flags\t\t: fpu sse2 abm bmi1\n' > "$1/with.cpuinfo"; printf 'flags\t\t: fpu sse2\n' > "$1/without.cpuinfo"
  local t cpu out want
  for t in "without|my_lzcnt(8)=28 my_lzcnt(0)=32|fail" "with|my_lzcnt(8)=28 my_lzcnt(0)=32|skip" \
    "without|my_lzcnt(8)=3 my_lzcnt(0)=other|pass" "with|my_lzcnt(8)=3 my_lzcnt(0)=other|pass" "with||fail" \
    "with|my_lzcnt(8)=7 my_lzcnt(0)=other|fail"; do
    IFS='|' read -r cpu out want <<<"$t"
    [ "$(CPUINFO=$1/$cpu.cpuinfo control_verdict "$out" abm "$LZ_NATIVE" "$LZ_BSR")" = "$want" ] || return 1
  done
}

run_tzcnt() {
  echo "== tzcnt: BMI1-less targets and the F3 0F BC encoding"
  local B="$WORK/tzcnt"; mkdir -p "$B"
  # 1. LLVM never relies on tzcnt(0)==width on a pre-BMI target (cttz, is_zero_poison=false)
  for cpu in core2 x86-64; do
    swarog_cc $cpu "" -O2 "$HERE/tzcnt_zero.ll" "$HERE/tzcnt_main.c" -o "$B/tz.$cpu.bin" 2> "$B/tz.$cpu.err" || { bad "tzcnt/$cpu build" "$(head -c 200 $B/tz.$cpu.err)"; continue; }
    check "tzcnt/$cpu native run: cttz(0)=width (zero case guarded)" bash -c "$B/tz.$cpu.bin | grep -q 'bad=0 z32(0)=32 z64(0)=64 z16(0)=16 z8(0)=8'"
    if [ $HAVE_SDE = 1 ]; then
      [ $cpu = core2 ] && chip=-mrm || chip=-p4p
      check "tzcnt/$cpu on SDE $chip (rep bsf executes as bsf)" bash -c "'$SDE' $chip -- $B/tz.$cpu.bin | grep -q 'bad=0 z32(0)=32 z64(0)=64'"
    fi
  done
  # 1b. control (the gate can fail): a HAND-WRITTEN tzcnt(0) is 32 on Haswell but not on
  # Merom, where F3 0F BC executes as BSF (destination undefined for a zero input)
  check "tzcnt/control: only the processor's flags excuse a native result (made-up processors)" control_selftest "$B"
  if [ $HAVE_SDE = 1 ]; then
    $CLANG -O2 "$HERE/asm_tzcnt.c" "$HERE/tzcnt_hand_main.c" -o "$B/hand.bin"
    check "tzcnt/control: hand-written tzcnt(0)=32 on SDE Haswell" bash -c "'$SDE' -hsw -- $B/hand.bin | grep -q 'my_tzcnt(0)=32 '"
    sde_control "tzcnt/control: hand-written tzcnt(0)!=32 on SDE Merom (executes as bsf)" -mrm "$B/hand.bin" bmi1 "$TZ_NATIVE" "$TZ_BSF"
  fi
  # ---- stage 3: the same questions for LZCNT (F3 0F BD executes as BSR on a CPU without LZCNT)
  for cpu in core2 x86-64; do
    swarog_cc $cpu "" -O2 "$HERE/lzcnt_zero.ll" "$HERE/lzcnt_main.c" -o "$B/lz.$cpu.bin" 2> "$B/lz.$cpu.err" || { bad "lzcnt/$cpu build" "$(head -c 200 $B/lz.$cpu.err)"; continue; }
    check "lzcnt/$cpu native run: ctlz(0)=width (zero fixup present)" bash -c "$B/lz.$cpu.bin | grep -q 'bad=0 l32(0)=32 l64(0)=64 l16(0)=16 l8(0)=8'"
    check "lzcnt/$cpu: LLVM emitted no lzcnt-encoded instruction (bsr + fixup)" bash -c "! objdump -d $B/lz.$cpu.bin | grep -q -w lzcnt && objdump -d $B/lz.$cpu.bin | grep -q -w bsr"
    if [ $HAVE_SDE = 1 ]; then
      [ $cpu = core2 ] && chip=-mrm || chip=-p4p
      check "lzcnt/$cpu on SDE $chip: ctlz(0)=width, all single bits right" bash -c "'$SDE' $chip -- $B/lz.$cpu.bin | grep -q 'bad=0 l32(0)=32 l64(0)=64'"
    fi
  done
  swarog_cc pentium-m "" -O2 -m32 -ffreestanding -c "$HERE/lzcnt_zero.ll" -o "$B/lz32.o"
  check "lzcnt/pentium-m (-m32): no lzcnt-encoded instruction" bash -c "test -s $B/lz32.o && ! objdump -d $B/lz32.o | grep -q -w lzcnt"
  swarog_cc ivybridge "" -O2 -mlzcnt -c "$HERE/lzcnt_zero.ll" -o "$B/lzivb.o"
  check "lzcnt/ivybridge: no lzcnt-encoded instruction" bash -c "test -s $B/lzivb.o && ! objdump -d $B/lzivb.o | grep -q -w lzcnt"
  # every _lzcnt/__lzcnt intrinsic of the inventory file, lowered for every rung CPU: none emits lzcnt
  for cpu in core2 x86-64 ivybridge; do
    swarog_cc $cpu "" -O2 -mbmi -mbmi2 -mlzcnt -mpopcnt -mtbm -madx -mmovbe -msse4.2 -c "$HERE/bmi_inventory.c" -o "$B/lzinv.$cpu.o"
    check "lzcnt/$cpu: inventory (all lzcnt intrinsics) has no lzcnt-encoded instruction" bash -c "test -s $B/lzinv.$cpu.o && ! objdump -d $B/lzinv.$cpu.o | grep -q -w lzcnt"
  done
  # control: a HAND-WRITTEN lzcnt gives different results without LZCNT. Haswell: lzcnt(8)=28, lzcnt(0)=32;
  # Merom / P4P / Ivy Bridge run the same bytes as BSR: bsr(8)=3.
  if [ $HAVE_SDE = 1 ]; then
    $CLANG -O2 "$HERE/asm_lzcnt.c" "$HERE/lzcnt_hand_main.c" -o "$B/lzhand.bin"
    check "lzcnt/control: hand-written lzcnt on SDE Haswell: lzcnt(8)=28 lzcnt(0)=32" bash -c "'$SDE' -hsw -- $B/lzhand.bin | grep -q 'my_lzcnt(8)=28 my_lzcnt(0)=32'"
    for chip in -mrm -p4p -ivb; do
      sde_control "lzcnt/control: hand-written lzcnt on SDE $chip executes as BSR: lzcnt(8)=3" $chip "$B/lzhand.bin" abm "$LZ_NATIVE" "$LZ_BSR"
    done
  fi
  # policy: unlike tzcnt there is NO NOTE tier: LLVM never emits lzcnt for a target without it,
  # so one in a binary is hand-written code and is a finding by default (both tools).
  $CLANG -O2 -c "$HERE/asm_lzcnt.c" -o "$B/al.o" # by clang alone: the pass replaces such a block
  check "lzcnt/check-isa core2: hand-written lzcnt is a finding by default" bash -c "$CHECKISA $B/al.o core2 > /dev/null; [ \$? = 1 ]"
  check "lzcnt/check-isa ivb: hand-written lzcnt is a finding by default" bash -c "$CHECKISA $B/al.o ivb > /dev/null; [ \$? = 1 ]"
  check "lzcnt/check-isa pentium-m: hand-written lzcnt is a finding by default" bash -c "$CHECKISA $B/al.o pentium-m > /dev/null; [ \$? = 1 ]"
  check "lzcnt/source scan finds the inline asm" bash -c "$SCAN src $HERE/asm_lzcnt.c | grep -q 'inline-asm x1'"
  if [ $HAVE_SDE = 1 ]; then
    check "lzcnt/scan-asm default on core2: finding (XED decodes F3 0F BD as BSR there; probed)" bash -c "$SCAN bin $B/al.o --cpu core2 > /dev/null; [ \$? = 1 ]"
    check "lzcnt/scan-asm default on ivybridge: finding" bash -c "$SCAN bin $B/al.o --cpu ivybridge > /dev/null; [ \$? = 1 ]"
    check "lzcnt/scan-asm default on pentium-m: finding" bash -c "$SCAN bin $B/al.o --cpu pentium-m > /dev/null; [ \$? = 1 ]"
    check "lzcnt/scan-asm on haswell (has LZCNT): clean" "$SCAN" bin "$B/al.o" --cpu haswell
    check "lzcnt/scan-asm --strict changes nothing (still a finding on core2)" bash -c "$SCAN bin $B/al.o --cpu core2 --strict > /dev/null; [ \$? = 1 ]"
  fi
  # 2. check-isa: tzcnt-encoded instructions are reported; --strict counts them
  swarog_cc core2 "" -O2 -c "$HERE/feat_strip.c" -o "$B/fs.o"
  check "tzcnt/check-isa default: NOTE printed, exit 0" bash -c "$CHECKISA $B/fs.o core2 | grep -q 'NOTE: .* tzcnt-encoded'"
  check "tzcnt/check-isa --strict: counted, exit != 0" bash -c "$CHECKISA $B/fs.o core2 --strict > /dev/null; [ \$? = 1 ]"
  # 3. hand-written tzcnt in inline asm, compiled by clang alone: scan-asm sees it
  $CLANG -O2 -c "$HERE/asm_tzcnt.c" -o "$B/at.o"
  # with the pass the same blocks are replaced (group inline): right on every processor
  swarog_cc core2 "" -O2 "$HERE/asm_tzcnt.c" "$HERE/tzcnt_hand_main.c" -o "$B/hand.sw.bin"
  check "tzcnt/hand-written, with the pass: tzcnt(0)=32" bash -c "$B/hand.sw.bin | grep -q 'my_tzcnt(0)=32 my_tzcnt(8)=3\$'"
  swarog_cc core2 "" -O2 "$HERE/asm_lzcnt.c" "$HERE/lzcnt_hand_main.c" -o "$B/lzhand.sw.bin"
  check "lzcnt/hand-written, with the pass: lzcnt(8)=28, lzcnt(0)=32" bash -c "$B/lzhand.sw.bin | grep -q 'my_lzcnt(8)=28 my_lzcnt(0)=32'"
  check "tzcnt/source scan finds the inline asm" bash -c "$SCAN src $HERE/asm_tzcnt.c | grep -q 'inline-asm x1'"
  if [ $HAVE_SDE = 1 ]; then
    check "tzcnt/scan-asm default: tzcnt reported in a NOTE" bash -c "$SCAN bin $B/at.o --cpu core2 | grep -q 'NOTE: 1 TZCNT-encoded'"
    check "tzcnt/scan-asm --strict on core2: hand-written tzcnt is a finding" bash -c "$SCAN bin $B/at.o --cpu core2 --strict > /dev/null; [ \$? = 1 ]"
    check "tzcnt/scan-asm --strict on haswell (has BMI1): clean" "$SCAN" bin "$B/at.o" --cpu haswell --strict
    check "tzcnt/scan-asm --strict on pentium-m (no BMI1): finding" bash -c "$SCAN bin $B/at.o --cpu pentium-m --strict > /dev/null; [ \$? = 1 ]"
    # rdtscp encoding (XED chip tables accept it everywhere)
    swarog_cc core2 "" -O2 -c "$HERE/asm_rdtscp.c" -o "$B/ar.o"
    check "rdtscp/scan-asm: hand-written rdtscp flagged on core2" bash -c "$SCAN bin $B/ar.o --cpu core2 > /dev/null; [ \$? = 1 ]"
    check "rdtscp/scan-asm: hand-written rdtscp flagged on pentium-m" bash -c "$SCAN bin $B/ar.o --cpu pentium-m > /dev/null; [ \$? = 1 ]"
    check "rdtscp/scan-asm: rdtscp clean on nehalem" "$SCAN" bin "$B/ar.o" --cpu nehalem
  else skip "tzcnt/rdtscp scan-asm" "SDE unset"; fi
  # 4. rdtscp opt-in: lfence; rdtsc, aux = 0, warning
  if swarog_cc core2 "rdtscp-lfence" -O2 "$HERE/rdtscp_run.c" -o "$B/rd.bin" 2> "$B/rd.err"; then
    check "rdtscp/opt-in warning names function and the aux caveat" bash -c "grep -q \"warning: opt-in 'rdtscp-lfence': lowering llvm.x86.rdtscp in function main.*processor id\" $B/rd.err"
    check "rdtscp/opt-in binary: no rdtscp, has lfence + rdtsc" bash -c "! objdump -d $B/rd.bin | grep -q -P '\\trdtscp' && objdump -d $B/rd.bin | grep -q -P '\\tlfence' && objdump -d $B/rd.bin | grep -q -P '\\trdtsc\\b'"
    if [ $HAVE_SDE = 1 ]; then
      check "rdtscp/opt-in runs on SDE Merom: monotonic, aux = 0" bash -c "'$SDE' -mrm -- $B/rd.bin | grep -q 'rdtscp monotonic=1 aux=0 aux2=0'"
      check "rdtscp/opt-in scan-asm clean for core2" "$SCAN" bin "$B/rd.bin" --cpu core2
    fi
  else bad "rdtscp opt-in build" "$(head -c 200 $B/rd.err)"; fi
  if swarog_cc pentium-m "rdtscp-lfence" -O2 -m32 -ffreestanding -c "$HERE/neg_rdtscp.c" -o "$B/rd32.o" 2> "$B/rd32.err"; then
    check "rdtscp/opt-in pentium-m (SSE2 lfence): no rdtscp, has lfence" bash -c "! objdump -d $B/rd32.o | grep -q -P '\\trdtscp' && objdump -d $B/rd32.o | grep -q -P '\\tlfence'"
    check "rdtscp/opt-in pentium-m check-isa" "$CHECKISA" "$B/rd32.o" pentium-m
  else bad "rdtscp pentium-m opt-in build" "$(head -c 200 $B/rd32.err)"; fi
  # an SSE2-less target has no lfence: error
  expect_error rdtscp-no-sse2 i586 "rdtscp-lfence" "-O2 -m32 -ffreestanding" "$HERE/neg_rdtscp.c" "rdtscp-lfence needs LFENCE"
}

# ---------------------------------------------------------------- runtime group
# SWARog Runtime, stage R2 (docs/runtime.md): getrandom and getcpu instead of instructions
run_runtime() {
  echo "== runtime: rdrand, rdseed, rdtscp and rdpid answered by the Linux kernel"
  local F="-mrdrnd -mrdseed -mrdpid" o c n
  for o in O0 O2; do
    if ! swarog_cc core2 rdseed-getrandom -$o $F "$HERE/runtime_run.c" -o rt.$o 2> rt.$o.err; then
      bad "runtime build -$o" "$(head -c 300 rt.$o.err)"; continue; fi
    check "runtime -$o: none of the instructions left" bash -c "! objdump -d rt.$o --no-show-raw-insn | grep -v '<main>' | grep -q -P '\\t(rdrand|rdseed|rdpid)'"
    check "runtime -$o: values, flags, distribution" ./rt.$o
    check "runtime -$o: a refused getrandom gives flag 0 and value 0" ./rt.$o blocked
    # The processor number against the instruction, on every processor this process may use.
    if grep -q -w rdtscp /proc/cpuinfo; then
      for c in $(python3 -I -c 'import os; print(*sorted(os.sched_getaffinity(0)))'); do
        check "runtime -$o: aux equals the RDTSCP instruction on cpu $c" taskset -c "$c" ./rt.$o aux
      done
    else skip "runtime -$o: aux against the instruction" "no RDTSCP on this host"; fi
  done
  swarog_cc core2 rdseed-getrandom -O2 $F -S -emit-llvm "$HERE/runtime_run.c" -o rt.ll 2> /dev/null
  check "runtime: node << 12 | cpu, as Linux writes TSC_AUX" bash -c "sed -n '/^define internal.*@swarog.rt.cpunode/,/^}/p;/^define/,/^}/p' rt.ll | grep -q -E 'shl i32 %[^,]*, 12'"
  check "runtime: two rdrand stay two calls after EarlyCSE" bash -c "SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin=$PLUGIN -passes='swarog-lower,function(early-cse)' $HERE/runtime_two.ll -S -o two.ll && test \$(grep -c 'call .*@swarog.rt.random.64' two.ll) = 2"
  # opt-in and refusals
  expect_error runtime-rdseed core2 "" "-O2 -mrdseed -mrdrnd -mrtm -mclflushopt -mclwb" "$HERE/neg_hard.c" \
    "cannot lower llvm.x86.rdseed.32 .*opt-in 'rdseed-getrandom'"
  check "runtime: hosted rdrand is not refused" bash -c "! grep -q 'cannot lower llvm.x86.rdrand' runtime-rdseed.err"
  printf '%s\n' '#include <immintrin.h>' 'unsigned f(unsigned *o) { return _rdrand32_step(o); }' > rtk.c
  expect_error runtime-kernel core2 "" "-O2 -mrdrnd -mno-red-zone -mcmodel=kernel" rtk.c "cannot lower llvm.x86.rdrand.32 .*looks like a kernel"
  expect_error runtime-not-linux core2 "" "-O2 -mrdrnd -ffreestanding --target=x86_64-unknown-freebsd" rtk.c "cannot lower llvm.x86.rdrand.32 .*not x86-64 or i386 Linux"
  # rdpid where the CPU has rdtscp: the instruction, no system call
  printf '%s\n' '#include <immintrin.h>' 'unsigned g(void) { return _rdpid_u32(); }' > rtp.c
  check "runtime: rdpid becomes rdtscp on ivybridge" bash -c "SWAROG_TARGET_CPU=ivybridge $CLANG -fpass-plugin=$PLUGIN -O2 -mrdpid -c rtp.c -o rtp.o && objdump -d rtp.o | grep -q rdtscp && ! objdump -d rtp.o | grep -q syscall"
  # 32-bit programs: int 0x80, position independent too
  for n in "" "-fPIC"; do
    if swarog_cc pentium-m "" -O2 -m32 $n -mrdrnd -nostdlib -static -fno-stack-protector "$HERE/runtime32.c" -o rt32 2> rt32.err; then
      check "runtime pentium-m 32-bit $n" ./rt32
      check "runtime pentium-m 32-bit $n check-isa" "$CHECKISA" rt32 pentium-m
    else bad "runtime 32-bit build $n" "$(head -c 300 rt32.err)"; fi
  done
}

# ---------------------------------------------------------------- table group
# Every key of the lowering table must name a real intrinsic of the LLVM under test.
run_table() {
  echo "== table: no dead lowering-table keys"
  echo 'target triple = "x86_64-unknown-linux-gnu"' > "$WORK/empty.ll"
  $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-list-classes "$WORK/empty.ll" -disable-output 2> "$WORK/classes.txt"
  # the listing must have run (a plugin that fails to load prints nothing, and every
  # "! grep" below would then pass on an empty file)
  check "table/plugin listing ran (LLVM $LLVM_MAJOR)" grep -q 'swarog-classes: lowering-table entries [1-9]' "$WORK/classes.txt"
  check "table/no key matches 'no LLVM intrinsic' (Intrinsic:: enum)" bash -c "! grep 'table key matches no LLVM intrinsic' $WORK/classes.txt"
  check "table/every rule prefix decides an intrinsic of LLVM $LLVM_MAJOR" bash -c "! grep 'rule prefix decides no LLVM intrinsic' $WORK/classes.txt"
  check "table/every rule feature is a known LLVM feature" bash -c "! grep 'rule feature unknown' $WORK/classes.txt"
  check "table/every llvm.x86.* intrinsic is classified" bash -c "! grep 'swarog-classes: unclassified' $WORK/classes.txt"
  # independent check against the TableGen source (llvm-tblgen on IntrinsicsX86.td)
  local TD=$LLVM_INC
  if command -v "$TBLGEN" > /dev/null && [ -f "$TD/llvm/IR/Intrinsics.td" ]; then
    "$TBLGEN" -gen-intrinsic-enums -intrinsic-prefix=x86 -I "$TD" "$TD/llvm/IR/Intrinsics.td" 2> /dev/null | grep -o 'x86_[A-Za-z0-9_]*' | sort -u > "$WORK/td_names.txt"
    $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-list-table "$WORK/empty.ll" -disable-output 2> "$WORK/table_keys.txt"
    check "table/tblgen: intrinsic list from IntrinsicsX86.td is non-trivial" bash -c "[ \$(wc -l < $WORK/td_names.txt) -gt 1000 ]"
    check "table/tblgen: every table key is an IntrinsicsX86.td intrinsic" "$HERE/check-table-keys.sh" "$WORK/td_names.txt" "$WORK/table_keys.txt"
    # generic intrinsics the pass lowers (LLVM 23+: llvm.pdep / llvm.pext) must exist in Intrinsics.td
    if [ "$LLVM_MAJOR" -ge 23 ]; then
      check "table/generic keys pdep, pext listed and defined in Intrinsics.td" bash -c "grep -q -x 'swarog-generic: pdep' $WORK/table_keys.txt && grep -q -x 'swarog-generic: pext' $WORK/table_keys.txt && grep -q -E 'def int_pdep\\b' $TD/llvm/IR/Intrinsics.td && grep -q -E 'def int_pext\\b' $TD/llvm/IR/Intrinsics.td"
    else
      check "table/no generic pdep, pext before LLVM 23" bash -c "! grep -q 'swarog-generic: p' $WORK/table_keys.txt"
    fi
    check "table/generic keys fma, fmuladd listed and defined in Intrinsics.td" bash -c "grep -q -x 'swarog-generic: fma' $WORK/table_keys.txt && grep -q -x 'swarog-generic: fmuladd' $WORK/table_keys.txt && grep -q -E 'def int_fma\\b' $TD/llvm/IR/Intrinsics.td && grep -q -E 'def int_fmuladd\\b' $TD/llvm/IR/Intrinsics.td"
  else skip "table/tblgen" "$TBLGEN or Intrinsics.td missing"; fi
  # exact feature per name (fixes after stage 4): the AVX-512 families by suffix, CRC32, VAES/VPCLMULQDQ
  $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-list-features "$WORK/empty.ll" -disable-output 2> "$WORK/features.txt"
  local kv
  for kv in avx512.mask.cvtpd2qq.256=avx512dq+avx512vl avx512.mask.cvtpd2qq.512=avx512dq \
            avx512.conflict.d.128=avx512cd+avx512vl avx512.dbpsadbw.512=avx512bw \
            avx512.permvar.qi.256=avx512vbmi+avx512vl avx512.vpdpbusd.128='avx512vnni+avx512vl|avxvnni' \
            avx512.vpdpbusd.512=avx512vnni avx512.vpmadd52h.uq.256='avx512ifma+avx512vl|avxifma' \
            avx512.mask.cvtpd2ps=avx512f+avx512vl avx512.mask.cvtpd2ps.512=avx512f \
            avx512.psrav.q.128=avx512f+avx512vl avx512.vpshufbitqmb.128=avx512bitalg+avx512vl \
            avx512bf16.dpbf16ps.256=avx512bf16+avx512vl sse42.crc32.32.8=crc32 sse42.pcmpistri128=sse4.2 \
            pclmulqdq=pclmul pclmulqdq.256=vpclmulqdq+avx pclmulqdq.512=vpclmulqdq+avx512f \
            aesni.aesenc.256=vaes+avx aesni.aesenc.512=vaes+avx512f vgf2p8mulb.512=gfni+avx512f \
            mmx.pavg.b=mmx+sse mmx.padd.q=mmx+sse2 sse.cvtpi2pd=sse2+mmx tdpbssd=amx-int8; do
    check "table/feature ${kv%%=*} -> ${kv#*=}" grep -q -x -F "swarog-feature: ${kv%%=*} ${kv#*=}" <(sed 's/ Native / /; s/ Hard / /; s/ OptIn / /' "$WORK/features.txt")
  done
  check "table/every feature spec names known LLVM features (incl. the refined AVX-512 ones)" bash -c "! grep 'rule feature unknown' $WORK/classes.txt"
  # a target with SSE4.2 but without the separate crc32 feature: CRC32 is lowered, not kept
  # native (the backend cannot select it: "Cannot select")
  printf '#include <immintrin.h>\nunsigned f(unsigned c, unsigned v) { return _mm_crc32_u32(c, v); }\n' > "$WORK/crc_feat.c"
  check "table/crc32 on +sse4.2 without +crc32: lowered (no crc32 insn, no backend crash)" bash -c "SWAROG_TARGET_CPU= SWAROG_TARGET_FEATURES=+sse4.2,+cx8,+fxsr,+mmx,+x87,+sse2 $CLANG -fpass-plugin=$PLUGIN -O2 -msse4.2 -c $WORK/crc_feat.c -o $WORK/crc_feat.o 2> $WORK/crc_feat.err && ! objdump -d $WORK/crc_feat.o | grep -q -w crc32"
  check "table/crc32 on nehalem stays native" bash -c "SWAROG_TARGET_CPU=nehalem $CLANG -fpass-plugin=$PLUGIN -O2 -msse4.2 -c $WORK/crc_feat.c -o $WORK/crc_nhm.o && objdump -d $WORK/crc_nhm.o | grep -q -w crc32"
  # AVX512F-only target: a DQ+VL intrinsic is not "native" any more (before: kept, llc aborted)
  printf '#include <immintrin.h>\n__m256i f(__m256d a) { return _mm256_cvtpd_epi64(a); }\n' > "$WORK/dq.c"
  check "table/avx512dq-on-knl: lowered, no vcvtpd2qq left" bash -c "SWAROG_TARGET_CPU=knl $CLANG -fpass-plugin=$PLUGIN -O2 -mavx512dq -mavx512vl -c $WORK/dq.c -o $WORK/dq.o && ! objdump -d $WORK/dq.o | grep -q vcvtpd2qq"
  # doc cross-check: zero FEATURE-MISMATCH, every non-exact name justified (needs the Intel guide file)
  local DC=${SWAROG_DOC_CACHE:-}
  if [ -n "$DC" ] && [ -f "$DC/data-latest.xml" ]; then
    check "table/doccheck --check: 0 FEATURE-MISMATCH, every non-EXACT feature justified" \
      env SWAROG_PLUGIN="$PLUGIN" python3 -I "$ROOT/tools/doccheck/doccheck.py" --check
  else skip "table/doccheck --check" "SWAROG_DOC_CACHE/data-latest.xml missing"; fi
}

# ---------------------------------------------------------------- crypto group
# Stage 4: AES-NI, PCLMULQDQ, SHA-NI, VAES, VPCLMULQDQ. Oracles: SDE -wsm (Westmere: AES, PCLMUL),
# the SHA chip (SHA_CHIP, default -glm: Goldmont has SHA-NI), -icl (Ice Lake: VAES, VPCLMULQDQ,
# AVX-512). The host (Ivy Bridge class) has AES-NI and PCLMULQDQ natively, so an ivybridge rung runs
# natively; the "lowerall" rungs force the software path (SWAROG_LOWER_ALL=1) on a CPU that has the
# instruction. Known-answer lines (FIPS-197, NIST SHA-1/SHA-256, GCM test case 2) are checked on the
# oracle and every rung in addition to the oracle comparison.
run_crypto() {
  local B="$WORK/crypto"; mkdir -p "$B"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local W="-Wall -Wno-unused-function -Wno-unused-variable"
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "core2-native|core2|-O2|native"
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|-p4p"
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-lowerall-O2|ivybridge|-O2|native" "ivb-lowerall-O0|ivybridge|-O0|native"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O2 $M32|native")
  local RS=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "core2-native|core2|-O2|native"
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|-p4p"
    "ivb-lowerall-O2|ivybridge|-O2|-ivb" "ivb-lowerall-O0|ivybridge|-O0|-ivb" "hsw-O2|haswell|-O2|-hsw"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O2 $M32|native")
  group_equiv aes "$HERE/crypto_equiv.c" "-DCR_AES -maes -mssse3 $W" -wsm "${R[@]}"
  group_equiv pclmul "$HERE/crypto_equiv.c" "-DCR_PCLMUL -mpclmul $W" -wsm "${R[@]}"
  group_equiv sha "$HERE/crypto_equiv.c" "-DCR_SHA -msha -mssse3 -msse4.1 $W" ${SHA_CHIP:--glm} "${RS[@]}"
  # the opt-in table variant must give the same bits (it is only the timing that differs)
  SWAROG_ALLOW=aes-table group_equiv aes_table "$HERE/crypto_equiv.c" "-DCR_AES -maes -mssse3 $W" -wsm \
    "core2-O2|core2|-O2|-mrm" "x86-64-O0|x86-64|-O0|-p4p" "pentium-m-m32|pentium-m|-O2 $M32|-p4"
  # VAES / VPCLMULQDQ 256-bit (needs AVX2 front end), oracle Ice Lake
  local RV=("core2-O2|core2|-O2|-mrm" "x86-64-O0|x86-64|-O0|-p4p" "ivb-O2|ivybridge|-O2|-ivb" "ivb-lowerall-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw")
  group_equiv vaes "$HERE/crypto_equiv.c" "-DCR_VAES -DCR_AVX512 -mvaes -maes -mavx512f -mavx512bw $W" ${VAES_CHIP:--icl} "${RV[@]}"
  group_equiv vpclmul "$HERE/crypto_equiv.c" "-DCR_VPCLMUL -DCR_AVX512 -mvpclmulqdq -mpclmul -mavx512f -mavx512bw $W" ${VAES_CHIP:--icl} "${RV[@]}"
  # known-answer lines: 1 on the oracle and on every rung
  if [ $HAVE_SDE = 1 ]; then
    local f kat ok n=0 bad=0
    for kat in aes:fips197_aes128_encrypt,fips197_aes192_encrypt,fips197_aes256_encrypt,fips197_aes128_decrypt,fips197_aes192_decrypt,fips197_aes256_decrypt,fips197_a1_last_round_key,sbox_known,sbox_inverse_ok,aes128_roundtrip,aes192_roundtrip,aes256_roundtrip \
               pclmul:clmul_known,ghash_gcm_testcase2_tag \
               sha:sha1_kat_abc,sha1_kat_empty,sha1_kat_448bit,sha256_kat_abc,sha256_kat_empty,sha256_kat_448bit \
               aes_table:fips197_aes128_encrypt,fips197_aes256_decrypt,sbox_known; do
      local g=${kat%%:*} t
      for f in $g.oracle.out $g.*.out; do
        [ -s "$f" ] || continue
        case $f in $g.*.oracle.out) continue ;; esac
        n=$((n+1))
        for t in $(echo "${kat#*:}" | tr ',' ' '); do
          grep -q "^$t 0000000000000001\$" "$f" || { bad=$((bad+1)); echo "  known answer $t wrong in $f"; }
        done
      done
    done
    [ $bad = 0 ] && ok_ "crypto/known answers (FIPS-197, NIST SHA-1/SHA-256, GCM tc2) on oracle and rungs ($n outputs)" || bad "crypto/known answers" "$bad wrong"
  fi
  # ---- pclmulqdq, many inputs (clmul_bulk.c): the lowered code and the instruction in one
  # program. Natively on a host with PCLMULQDQ (10^7 random pairs x 5 products and the edge
  # pairs); else under SDE Westmere with 10^5 pairs.
  local bulk="" bn=${SWAROG_CLMUL_BULK:-10000000}
  if grep -q -w pclmulqdq /proc/cpuinfo 2> /dev/null; then bulk=native
  elif [ $HAVE_SDE = 1 ]; then bulk=sde; bn=100000; fi
  if [ -z "$bulk" ]; then skip "crypto/clmul_bulk" "no PCLMULQDQ and no SDE"
  else
    local r cpu flags n
    $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o"
    for r in "core2|-O2" "x86-64|-O0" "pentium-m|-O2 $M32" "pentium-m|-O0 $M32"; do
      cpu=${r%%|*}; flags=${r#*|}; n="$B/bulk.$cpu${flags%% *}"
      # The 32-bit programs need the 32-bit C library (not in the C guest image).
      if [[ $flags == *-m32* ]] && ! [ -e /lib32/ld-linux.so.2 -a -e /usr/lib32/libc.so.6 -a -e /usr/lib32/libgcc_s.so.1 ]; then
        skip "crypto/clmul_bulk $cpu $flags" "no 32-bit C library"; continue; fi
      if ! swarog_cc $cpu "" $flags -mpclmul -DBULK_SW -c "$HERE/clmul_bulk.c" -o "$n.sw.o" 2> "$n.err" ||
         ! $CLANG -O2 ${flags#* } -mpclmul -c "$HERE/clmul_bulk.c" -o "$n.hw.o" 2>> "$n.err"; then bad "crypto/clmul_bulk $cpu $flags build" "$(head -c 200 "$n.err")"; continue; fi
      if [[ $flags == *-m32* ]]; then
        ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$n.sw.o" "$n.hw.o" "$B/start32.o" /usr/lib32/libc.so.6 /usr/lib32/libgcc_s.so.1 -o "$n.bin" 2>> "$n.err"
      else $CLANG "$n.sw.o" "$n.hw.o" -o "$n.bin" 2>> "$n.err"; fi
      local run=(); [ $bulk = sde ] && { [[ $flags == *-m32* ]] && run=(sde32 -wsm) || run=(sde -wsm); }
      check "crypto/clmul_bulk $cpu $flags ($bulk): lowered = pclmulqdq, $bn random pairs + edge" bash -c "! objdump -d $n.sw.o | grep -q -P '\\tv?pclmul' && ${run[*]} $n.bin $bn | tee $n.out | grep -q ' 0 differ\$'"
    done
  fi
  # ---- inventory: exactly these intrinsics survive the front end as llvm.x86.*
  local o
  for o in O0 O2; do
    $CLANG -$o -maes -mpclmul -msha -mvaes -mvpclmulqdq -mavx512f -mssse3 -msse4.1 -S -emit-llvm "$HERE/crypto_inventory.c" -o "$B/inv.$o.ll" 2> "$B/inv.$o.err"
    local got; got=$(grep -o 'llvm\.x86\.[A-Za-z0-9_.]*' "$B/inv.$o.ll" | grep -v -E 'llvm\.x86\.(sse|avx)' | sort -u | tr '\n' ' ')
    local exp="llvm.x86.aesni.aesdec llvm.x86.aesni.aesdec.256 llvm.x86.aesni.aesdec.512 llvm.x86.aesni.aesdeclast llvm.x86.aesni.aesdeclast.256 llvm.x86.aesni.aesdeclast.512 llvm.x86.aesni.aesenc llvm.x86.aesni.aesenc.256 llvm.x86.aesni.aesenc.512 llvm.x86.aesni.aesenclast llvm.x86.aesni.aesenclast.256 llvm.x86.aesni.aesenclast.512 llvm.x86.aesni.aesimc llvm.x86.aesni.aeskeygenassist llvm.x86.pclmulqdq llvm.x86.pclmulqdq.256 llvm.x86.pclmulqdq.512 llvm.x86.sha1msg1 llvm.x86.sha1msg2 llvm.x86.sha1nexte llvm.x86.sha1rnds4 llvm.x86.sha256msg1 llvm.x86.sha256msg2 llvm.x86.sha256rnds2 "
    [ "$got" = "$exp" ] && ok_ "crypto/inventory -$o: exactly the 24 expected llvm.x86.* names" || bad "crypto/inventory -$o" "$got"
  done
  # every one of them is lowered on every rung CPU and the object has nothing outside the CPU
  local c cpu lvl extra nm
  for c in core2:core2 x86-64:x86-64 ivybridge:ivb pentium-m:pentium-m; do
    cpu=${c%%:*}; lvl=${c##*:}; extra=""
    [ $cpu = pentium-m ] && extra="-m32 -ffreestanding"
    for o in O0 O2; do
      nm="$B/cinv-$cpu-$o"
      if ! SWAROG_LOWER_ALL=1 swarog_cc $cpu "" -$o -maes -mpclmul -msha -mvaes -mvpclmulqdq -mavx512f -mssse3 -msse4.1 $extra -c "$HERE/crypto_inventory.c" -o "$nm.o" 2> "$nm.err"; then
        bad "crypto/inventory $cpu -$o build" "$(head -c 200 $nm.err)"; continue; fi
      check "crypto/inventory $cpu -$o: lowered, check-isa ($lvl)" "$CHECKISA" "$nm.o" "$lvl"
      new_symbols "crypto/inventory $cpu -$o" "$nm.o" "$HERE/crypto_inventory.c" "-$o -maes -mpclmul -msha -mvaes -mvpclmulqdq -mavx512f -mssse3 -msse4.1 $extra"
      [ $HAVE_SDE = 1 ] && check "crypto/inventory $cpu -$o: scan-asm" "$SCAN" bin "$nm.o" --cpu "$cpu" || true
      check "crypto/inventory $cpu -$o: no AES/PCLMUL/SHA mnemonic" bash -c "! objdump -d $nm.o | grep -P '\\t(v?aes|v?pclmul|sha)[a-z0-9]*\\s'"
    done
  done
  # targets that have the feature keep the instruction native (default, no lower-all)
  swarog_cc westmere "" -O2 -maes -mpclmul -c "$HERE/crypto_inventory_a.c" -o "$B/native-wsm.o" 2> /dev/null
  check "crypto/westmere keeps aesenc/aesdec/aesimc/aeskeygenassist/pclmulqdq native" bash -c "for m in aesenc aesenclast aesdec aesdeclast aesimc aeskeygenassist; do objdump -d $B/native-wsm.o | grep -q -w \$m || exit 1; done; objdump -d $B/native-wsm.o | grep -q -P '\\tpclmul'"
  swarog_cc goldmont "" -O2 -msha -mssse3 -msse4.1 -c "$HERE/crypto_inventory_s.c" -o "$B/native-glm.o" 2> /dev/null
  check "crypto/goldmont keeps sha1rnds4..sha256msg2 native" bash -c "for m in sha1rnds4 sha1nexte sha1msg1 sha1msg2 sha256rnds2 sha256msg1 sha256msg2; do objdump -d $B/native-glm.o | grep -q -w \$m || exit 1; done"
  swarog_cc icelake-client "" -O2 -maes -mvaes -mvpclmulqdq -mavx512f -c "$HERE/crypto_inventory_v.c" -o "$B/native-icl.o" 2> /dev/null
  check "crypto/icelake keeps vaesenc/vaesdec/vpclmulqdq (256/512) native" bash -c "for m in vaesenc vaesenclast vaesdec vaesdeclast; do objdump -d $B/native-icl.o | grep -q -w \$m || exit 1; done; objdump -d $B/native-icl.o | grep -q -P '\\tvpclmul.*zmm' && objdump -d $B/native-icl.o | grep -q -P '\\tvpclmul.*ymm'"
  # a target with AES but not VAES keeps the 128-bit instruction and lowers the 256-bit form
  swarog_cc ivybridge "" -O2 -maes -mpclmul -mvaes -mvpclmulqdq -mavx2 -c "$HERE/crypto_inventory_v.c" -o "$B/ivb-v.o" 2> /dev/null
  # (Ivy Bridge has AVX: the 128-bit forms that stay native are VEX encoded, vaesenc / vpclmul..dq on xmm)
  check "crypto/ivybridge: 256-bit VAES/VPCLMUL lowered (no ymm/zmm vaes*/vpclmul*), 128-bit stays native (vaesenc xmm)" bash -c "! objdump -d $B/ivb-v.o | grep -P '\\tv(aes|pclmul)[a-z0-9]*\\s.*[yz]mm' && objdump -d $B/ivb-v.o | grep -q -P '\\tvaesenc\\s.*xmm' && objdump -d $B/ivb-v.o | grep -q -P '\\tvpclmul[a-z0-9]*\\s.*xmm'"
  # the opt + llc path (as in rust-matrix): 256/512-bit VPCLMULQDQ / VAES must be lowered or
  # refused by the pass, never reach llc on a CPU without them ("Do not know how to split")
  cat > "$B/vwide.ll" <<'EOS'
declare <4 x i64> @llvm.x86.pclmulqdq.256(<4 x i64>, <4 x i64>, i8 immarg)
declare <8 x i64> @llvm.x86.pclmulqdq.512(<8 x i64>, <8 x i64>, i8 immarg)
declare <4 x i64> @llvm.x86.aesni.aesenc.256(<4 x i64>, <4 x i64>)
declare <8 x i64> @llvm.x86.aesni.aesenc.512(<8 x i64>, <8 x i64>)
define <4 x i64> @c256(<4 x i64> %a, <4 x i64> %b) #0 { %r = call <4 x i64> @llvm.x86.pclmulqdq.256(<4 x i64> %a, <4 x i64> %b, i8 17) ret <4 x i64> %r }
define <8 x i64> @c512(<8 x i64> %a, <8 x i64> %b) #1 { %r = call <8 x i64> @llvm.x86.pclmulqdq.512(<8 x i64> %a, <8 x i64> %b, i8 1) ret <8 x i64> %r }
define <4 x i64> @e256(<4 x i64> %a, <4 x i64> %b) #0 { %r = call <4 x i64> @llvm.x86.aesni.aesenc.256(<4 x i64> %a, <4 x i64> %b) ret <4 x i64> %r }
define <8 x i64> @e512(<8 x i64> %a, <8 x i64> %b) #1 { %r = call <8 x i64> @llvm.x86.aesni.aesenc.512(<8 x i64> %a, <8 x i64> %b) ret <8 x i64> %r }
attributes #0 = { "target-features"="+avx,+avx2,+pclmul,+aes,+vpclmulqdq,+vaes" }
attributes #1 = { "target-features"="+avx512f,+evex512,+pclmul,+aes,+vpclmulqdq,+vaes" }
EOS
  for cpu in ivybridge haswell core2; do
    if SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/vwide.ll" -o "$B/vwide.$cpu.bc" 2> "$B/vwide.$cpu.err" &&
       $LLC -O2 -mcpu=$cpu -filetype=obj "$B/vwide.$cpu.bc" -o "$B/vwide.$cpu.o" 2>> "$B/vwide.$cpu.err"; then
      check "crypto/opt+llc $cpu: pclmulqdq/aesenc .256/.512 lowered (no ymm/zmm vpclmul/vaes)" bash -c "! objdump -d $B/vwide.$cpu.o | grep -P '\\tv(aes|pclmul)[a-z0-9]*\\s.*[yz]mm'"
    else bad "crypto/opt+llc $cpu: pclmulqdq/aesenc .256/.512" "$(grep -m1 -E 'split|swarog|LLVM ERROR' $B/vwide.$cpu.err)"; fi
  done
  # escape hatch: an explicit -aes on an AES-NI CPU (e.g. a SKU with AES fused off) forces the software path
  # sentinel for the AES-NI correction (hasAesNiCpu): LLVM 18, 19 and 23 leave aes out of
  # westmere..broadwell; if a version adds it, this fails and the correction can be revisited
  check "crypto/LLVM $LLVM_MAJOR still omits aes for -march=ivybridge/haswell (correction needed)" bash -c "! $CLANG -march=ivybridge -dM -E -x c /dev/null | grep -q __AES__ && ! $CLANG -march=haswell -dM -E -x c /dev/null | grep -q __AES__"
  SWAROG_TARGET_FEATURES="-aes" swarog_cc ivybridge "" -O2 -maes -mpclmul -c "$HERE/crypto_inventory_a.c" -o "$B/ivb-noaes.o" 2> "$B/ivb-noaes.err"
  check "crypto/ivybridge with explicit -aes: no aes instruction (software path), pclmul still native" bash -c "test -s $B/ivb-noaes.o && ! objdump -d $B/ivb-noaes.o | grep -q -P '\\tv?aes' && objdump -d $B/ivb-noaes.o | grep -q -P '\\tv?pclmul'"
  # opt-in aes-table: warning names the function and the caveat
  if SWAROG_ALLOW=aes-table swarog_cc core2 "aes-table" -O2 -maes -mpclmul -c "$HERE/crypto_inventory_a.c" -o "$B/tbl.o" 2> "$B/tbl.err"; then
    check "crypto/aes-table warning names the function and says not constant time" bash -c "grep -q \"warning: opt-in 'aes-table': lowering llvm.x86.aesni.aesenc in function .*NOT constant time\" $B/tbl.err"
  else bad "crypto/aes-table build" "$(head -c 200 $B/tbl.err)"; fi
  # default (no opt-in) emits NO warning: the constant-time lowering is the default
  swarog_cc core2 "" -O2 -maes -mpclmul -c "$HERE/crypto_inventory_a.c" -o "$B/ct.o" 2> "$B/ct.err"
  check "crypto/default AES lowering is silent (constant time, no opt-in needed)" bash -c "! grep -q warning $B/ct.err && test -s $B/ct.o"
  # Key Locker stays a hard error
}

# ---------------------------------------------------------------- ct group
# Constant-time evidence for the lowered crypto helpers (stage 4).
#  (a) static: a taint walk over every swarog.aes.* / swarog.clmul* / swarog.sha* helper, right after
#      lowering and again after the full -O2 pipeline: no secret-dependent branch, select, switch,
#      address, shift amount, division, or foreign call.
#  (b) the checker itself is tested: the opt-in table AES and a deliberately branching clmul MUST be rejected.
#  (c) machine level: the final -O2 code of the AES / SHA helpers has no conditional jump and no
#      indexed (data-dependent) memory operand.
run_ct() {
  local B="$WORK/ct"; mkdir -p "$B"
  local W="-Wall -Wno-unused-function -Wno-unused-variable"
  local AF="-maes -mpclmul -msha -mssse3 -msse4.1 -mvaes -mvpclmulqdq -mavx512f"
  local o cpu
  for o in O0 O2; do
    $CLANG -$o $AF -DCR_AES -DCR_PCLMUL -DCR_SHA -DCR_VAES -DCR_VPCLMUL -DCR_AVX512 $W -S -emit-llvm "$HERE/crypto_equiv.c" -o "$B/ce.$o.ll" || { bad "ct/$o frontend"; continue; }
  done
  for cpu in core2 x86-64 ivybridge; do
    for o in O0 O2; do
      # (a1) right after lowering
      if SWAROG_LOWER_ALL=1 SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-ct-check "$B/ce.$o.ll" -disable-output 2> "$B/ct1.$cpu.$o.txt"; then
        check "ct/$cpu -$o: static taint check after lowering: 0 violations" bash -c "grep -q ' 0 violation(s)\$' $B/ct1.$cpu.$o.txt && ! grep -q VIOLATION $B/ct1.$cpu.$o.txt && [ \$(grep -c ': ok (' $B/ct1.$cpu.$o.txt) -ge 17 ]"
      else bad "ct/$cpu -$o: static check after lowering" "$(grep -m1 VIOLATION $B/ct1.$cpu.$o.txt)"; fi
      # (a2) after the whole optimizer
      if SWAROG_LOWER_ALL=1 SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,default<O2>,swarog-ct-check' "$B/ce.$o.ll" -disable-output 2> "$B/ct2.$cpu.$o.txt"; then
        check "ct/$cpu -$o: static taint check after the -O2 pipeline: 0 violations" bash -c "grep -q ' 0 violation(s)\$' $B/ct2.$cpu.$o.txt && [ \$(grep -c ': ok (' $B/ct2.$cpu.$o.txt) -ge 17 ]"
      else bad "ct/$cpu -$o: static check after -O2" "$(grep -m1 VIOLATION $B/ct2.$cpu.$o.txt)"; fi
    done
  done
  # the 32-bit helper (clmul_ct32), before and after the optimizer
  $CLANG -O2 $AF -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H -DCR_PCLMUL $W -S -emit-llvm "$HERE/crypto_equiv.c" -o "$B/ce32.ll"
  for o in "swarog-lower" "swarog-lower,default<O2>,swarog-ct-check"; do
    check "ct/pentium-m -m32 ($o): swarog.clmul64 has 0 violations" bash -c "SWAROG_TARGET_CPU=pentium-m $OPT -load-pass-plugin=$PLUGIN -passes='$o' -swarog-ct-check $B/ce32.ll -disable-output 2> $B/ct32.txt; grep -q 'swarog.clmul64: ok' $B/ct32.txt && ! grep -q VIOLATION $B/ct32.txt"
  done
  # the helpers analysed (one line per helper), for the record
  check "ct/helper set: 6 AES, clmul64, 4 sha1rnds4, 6 other SHA, per-width" bash -c "for h in aes.enc aes.enclast aes.dec aes.declast aes.imc aes.keygen clmul64 sha1rnds4.0 sha1rnds4.1 sha1rnds4.2 sha1rnds4.3 sha1nexte sha1msg1 sha1msg2 sha256rnds2 sha256msg1 sha256msg2; do grep -q \"swarog.\$h: ok\" $B/ct1.core2.O2.txt || { echo missing \$h; exit 1; }; done"
  # (b) controls: the checker must reject these
  if SWAROG_ALLOW=aes-table SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-ct-check "$B/ce.O2.ll" -disable-output 2> "$B/ctneg1.txt"; then
    bad "ct/control: opt-in aes-table must be rejected by the checker" "accepted"
  else check "ct/control: opt-in aes-table is rejected (secret-dependent address)" bash -c "grep -q 'swarog.aes.tbl.enc: VIOLATION secret-dependent address' $B/ctneg1.txt && grep -q 'swarog.aes.tbl.keygen: VIOLATION' $B/ctneg1.txt"; fi
  if SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-ct-check -swarog-debug-crypto-mutation=6 "$B/ce.O2.ll" -disable-output 2> "$B/ctneg2.txt"; then
    bad "ct/control: a clmul with a data-dependent branch must be rejected" "accepted"
  else check "ct/control: clmul with a data-dependent branch is rejected" bash -c "grep -q 'swarog.clmul64: VIOLATION conditional branch on secret data' $B/ctneg2.txt"; fi
  # the checker also sees through the full pipeline for the branchy clmul
  if SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,default<O2>,swarog-ct-check' -swarog-debug-crypto-mutation=6 "$B/ce.O2.ll" -disable-output 2> "$B/ctneg3.txt"; then
    bad "ct/control: branchy clmul must be rejected after -O2 as well" "accepted"
  else ok_ "ct/control: branchy clmul is rejected after the -O2 pipeline too"; fi
  # (c) machine level, core2 and x86-64 and 32-bit pentium-m, final -O2 code
  local tgt
  for tgt in "core2:" "x86-64:" "pentium-m:-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"; do
    cpu=${tgt%%:*}; local extra=${tgt#*:}
    if ! SWAROG_LOWER_ALL=1 swarog_cc $cpu "" -O2 $AF $extra -DCR_AES -DCR_PCLMUL -DCR_SHA -c "$HERE/crypto_equiv.c" -o "$B/m.$cpu.o" 2> "$B/m.$cpu.err"; then bad "ct/$cpu machine build" "$(head -c 200 $B/m.$cpu.err)"; continue; fi
    objdump -d --no-show-raw-insn -M intel "$B/m.$cpu.o" > "$B/m.$cpu.s"
    local h nj ni
    for h in swarog.clmul64 swarog.aes.enc swarog.aes.enclast swarog.aes.dec swarog.aes.declast swarog.aes.imc swarog.aes.keygen swarog.sha1rnds4.0 swarog.sha1rnds4.2 swarog.sha1msg2 swarog.sha256rnds2 swarog.sha256msg2; do
      awk -v h="<$h>:" '$2==h {f=1; next} /^$/ {f=0} f' "$B/m.$cpu.s" > "$B/f.$cpu.$h.s"
      nj=$(grep -c -E '\sj(a|ae|b|be|c|e|g|ge|l|le|na|nae|nb|nbe|nc|ne|ng|nge|nl|nle|no|np|ns|nz|o|p|pe|po|s|z|cxz|ecxz|rcxz)\s' "$B/f.$cpu.$h.s")
      ni=$(grep -c . "$B/f.$cpu.$h.s")
      [ "$ni" -gt 0 ] && [ "$nj" = 0 ] && ok_ "ct/$cpu machine code $h: $ni instructions, 0 conditional jumps" || bad "ct/$cpu machine code $h" "instructions=$ni cond-jumps=$nj"
    done
    # no memory operand with an index register in the AES / SHA helpers (a table lookup would have one)
    local idx
    idx=$(cat "$B"/f.$cpu.swarog.aes.*.s "$B"/f.$cpu.swarog.sha*.s "$B"/f.$cpu.swarog.clmul64.s | grep -v -w lea | grep -c -E '\[[a-z0-9]+\+[a-z0-9]+\*[1248]')
    # clmul: only multiply instructions, no library call for a 64-bit multiply (__muldi3)
    check "ct/$cpu machine code swarog.clmul64: $(grep -c -E '\s(i?mul|pmuludq)\s' "$B/f.$cpu.swarog.clmul64.s") multiplies, no library call" bash -c "! nm -u $B/m.$cpu.o | grep -q -E 'muldi|multi' && ! grep -E '\scall\s' $B/f.$cpu.swarog.clmul64.s | grep -q -v -E 'swarog\.clmul64\+'"
    [ "$idx" = 0 ] && ok_ "ct/$cpu machine code: no indexed memory operand in the AES/SHA/clmul helpers" || bad "ct/$cpu indexed memory operands" "$idx"
  done
  # (d) variable shuffles (ct_shuffle.c): the native pshufb / vpermd / vpermps are constant time
  local SF="-O2 -mssse3 -mavx2" want
  $CLANG $SF $W -S -emit-llvm "$HERE/ct_shuffle.c" -o "$B/sh.ll"
  for cpu in core2 x86-64 ivybridge; do
    for o in "swarog-lower,swarog-ct-check" "swarog-lower,default<O2>,swarog-ct-check"; do
      check "ct/shuffle $cpu ($o): 5 functions, 0 violations" bash -c "SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin=$PLUGIN -passes='$o' $B/sh.ll -disable-output 2> $B/sh.$cpu.txt; [ \$(grep -c 'swarog_ct_probe_.*: ok (' $B/sh.$cpu.txt) = 5 ] && ! grep -q VIOLATION $B/sh.$cpu.txt"
    done
  done
  check "ct/control: shuffles by variable element extracts are rejected (pshufb, vpermd)" bash -c "! SWAROG_TARGET_CPU=x86-64 $OPT -load-pass-plugin=$PLUGIN -passes='swarog-lower,swarog-ct-check' -swarog-debug-shuffle-mutation=3 $B/sh.ll -disable-output 2> $B/shneg.txt; grep -q 'probe_pshufb: VIOLATION vector element selected by a secret index' $B/shneg.txt && grep -q 'probe_permd: VIOLATION' $B/shneg.txt"
  # machine code: no conditional jump, no indexed memory operand
  for tgt in "core2:" "x86-64:" "pentium-m:-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"; do
    cpu=${tgt%%:*}; extra=${tgt#*:}
    if ! swarog_cc $cpu "" $SF $extra $W -c "$HERE/ct_shuffle.c" -o "$B/sh.$cpu.o" 2> "$B/sh.$cpu.err"; then bad "ct/shuffle $cpu machine build" "$(head -c 200 "$B/sh.$cpu.err")"; continue; fi
    objdump -d --no-show-raw-insn -M intel "$B/sh.$cpu.o" > "$B/sh.$cpu.s"
    check "ct/shuffle $cpu machine code: 5 functions, no conditional jump, no indexed memory operand" bash -c "[ \$(grep -c '^[0-9a-f]* <swarog_ct_probe_' $B/sh.$cpu.s) = 5 ] && ! grep -v -w -E 'lea|nop[wl]?|jmp' $B/sh.$cpu.s | grep -E '\\sj[a-z]+\\s|\\[[a-z0-9]+\\+[a-z0-9]+\\*[1248]'"
  done
  ct_intext # groups/intext.sh: GFNI and IFMA
}

# ---------------------------------------------------------------- fp group
# Fixes after stage 4: cmp predicates 8..31 without AVX, vcvtps2ph rounding modes and
# MXCSR, FMA NaN rules (fp_equiv.c). Oracle: native AVX/FMA/F16C on SDE Haswell; the
# FMA oracle uses fixed instruction forms (see fp_equiv.c, -DFMA_ASM_ORACLE).
run_fp() {
  local B="$WORK/fp"; mkdir -p "$B"
  local FE="-mavx -mfma -mf16c -Wall -Wno-unused-function -Wno-unused-parameter"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  ORACLE_FE="-DFMA_ASM_ORACLE" group_equiv fp "$HERE/fp_equiv.c" "$FE" -hsw \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "core2-native|core2|-O2|native" \
    "x86-64-O2|x86-64|-O2|-p4p" "ivb-O2|ivybridge|-O2|-ivb" "ivb-native|ivybridge|-O2|native" \
    "hsw-lowerall-O2|haswell|-O2|-hsw" \
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|-p4" \
    "core2-fmaint-O2|core2|-O2|-mrm" "pentium-m-m32-fmaint|pentium-m|-O2 $M32|-p4"
  # f32 FMA, random triples by class (fma_rand.c): subnormal/overflow/cancellation/ties decided
  # by a tiny addend/addend >> product/specials; both f32 implementations, run natively
  ORACLE_FE="-DFMA_ASM_ORACLE" group_equiv fmarand "$HERE/fma_rand.c" "-mavx -mfma -Wall -Wno-unused-function" -hsw \
    "core2-O2|core2|-O2|native" "x86-64-O0|x86-64|-O0|native" "ivb-O2|ivybridge|-O2|native" \
    "core2-fmaint-O2|core2|-O2|native"
  # the forms with an AVX-512 rounding operand (Rust and hand-written IR call them)
  ORACLE_FE="-DFMA_ASM_ORACLE" group_equiv fma512 "$HERE/fma512_equiv.c" "-mavx512f -Wall -Wno-unused-function" -skx \
    "core2-O2|core2|-O2|-mrm" "x86-64-O0|x86-64|-O0|-p4p" "ivb-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw"
  # vectors of four and more pieces: every lane against a scalar computation, no oracle needed
  local o
  for o in O0 O2; do
    if $CLANG -$o -c "$HERE/wide_chunks_main.c" -o "$B/wm.$o.o" && swarog_cc core2 "" -$o -Wno-override-module -c "$HERE/wide_chunks.ll" -o "$B/wc.$o.o" 2> "$B/wc.err" &&
       $CLANG "$B/wm.$o.o" "$B/wc.$o.o" -lm -o "$B/wc.$o"; then check "fp/wide vectors in pieces core2-$o" "$B/wc.$o"
    else bad "fp/wide vectors in pieces core2-$o" "$(head -c 300 "$B/wc.err")"; fi
  done
  # rounding to an integer and half <-> float under 8 MXCSR settings (RC, DAZ, FTZ)
  group_equiv round "$HERE/round_equiv.c" "-mavx -mf16c -Wall -Wno-unused-function" -hsw \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "core2-native|core2|-O2|native" \
    "x86-64-O2|x86-64|-O2|-p4p" "ivb-native|ivybridge|-O2|native" \
    "ivb-lowerall-O2|ivybridge|-O2|native" \
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|native"
  # the double sequence uses SSE2 arithmetic, never x87 (TwoSum is not error-free in extended precision)
  if [ -s "$WORK/fp.pentium-m-m32.bin" ]; then
    check "fp/fma round-to-odd on pentium-m -m32: SSE2 double arithmetic (addsd/cvtps2pd), no x87 fadd/fmul" bash -c "objdump -d --no-show-raw-insn $WORK/fp.pentium-m-m32.bin | grep -q -E 'addsd|addpd' && ! objdump -d --no-show-raw-insn $WORK/fp.pentium-m-m32.bin | grep -q -E '\s(fadd|fmul|fsub)[lsp]?\s'"
  fi
  # f32 FMA under -ffast-math (function attributes unsafe-fp-math & co. in LLVM <= 20): the TwoSum
  # must survive; ties decided by an addend far below the double lsb (1+2^-12)^2 +- 2^-60
  cat > "$B/fmatie.c" <<'EOS'
#include <stdio.h>
#include <string.h>
__attribute__((noinline)) float f(float a, float b, float c) { return __builtin_fmaf(a, b, c); }
static unsigned u(float x) { unsigned v; memcpy(&v, &x, 4); return v; }
static float fl(unsigned v) { float x; memcpy(&x, &v, 4); return x; }
int main(void) {
  volatile unsigned a = 0x3F800800u, na = 0xBF800800u, c = 0x21800000u, nc = 0xA1800000u, z = 0;
  printf("%08x %08x %08x %08x\n", u(f(fl(a), fl(a), fl(c))), u(f(fl(na), fl(a), fl(nc))),
         u(f(fl(a), fl(a), fl(nc))), u(f(fl(a), fl(a), fl(z))));
  return 0;
}
EOS
  # fused: 3f801001 bf801001 3f801000 3f801000; unfused (a*b rounded to even first): 3f801000 x4
  local FUSED="3f801001 bf801001 3f801000 3f801000" UNF="3f801000 bf801000 3f801000 3f801000"
  if swarog_cc core2 "" -O2 -mfma -ffast-math "$B/fmatie.c" -o "$B/fmatie-fast" 2> "$B/fmatie-fast.err"; then
    check "fp/fma -ffast-math: round-to-odd ties still exact ($FUSED)" bash -c "[ \"\$($B/fmatie-fast)\" = '$FUSED' ]"
  else bad "fp/fma -ffast-math build" "$(head -c 300 $B/fmatie-fast.err)"; fi
  for impl in odd int; do
    if SWAROG_FMA_IMPL=$impl swarog_cc core2 "" -O2 -mfma "$B/fmatie.c" -o "$B/fmatie-$impl" 2> "$B/fmatie-$impl.err"; then
      check "fp/fma ties exact with SWAROG_FMA_IMPL=$impl, no warning" bash -c "[ \"\$($B/fmatie-$impl)\" = '$FUSED' ] && ! grep -q warning $B/fmatie-$impl.err"
    else bad "fp/fma $impl build" "$(head -c 300 $B/fmatie-$impl.err)"; fi
  done
  # opt-in fma-unfused: multiply then add (two roundings), a warning per use naming the function
  if swarog_cc core2 "fma-unfused" -O2 -mfma "$B/fmatie.c" -o "$B/fmatie-unf" 2> "$B/fmatie-unf.err"; then
    check "fp/fma-unfused: two roundings ($UNF)" bash -c "[ \"\$($B/fmatie-unf)\" = '$UNF' ]"
    check "fp/fma-unfused: warning names llvm.fma.f32 in function f" grep -q "warning: opt-in 'fma-unfused': lowering llvm.fma.f32 in function f: .*two roundings" "$B/fmatie-unf.err"
  else bad "fp/fma-unfused build" "$(head -c 300 $B/fmatie-unf.err)"; fi
  # fma-unfused is a multiply and an add and nothing else; a NaN input still gives a NaN
  cat > "$B/fmaunf.c" <<'EOS'
#include <immintrin.h>
__m256 f(__m256 a, __m256 b, __m256 c) { return _mm256_fmadd_ps(a, b, c); }
EOS
  cat > "$B/fmanan.c" <<'EOS'
#include <immintrin.h>
#include <stdio.h>
__m256 f(__m256 a, __m256 b, __m256 c);
int main(void) {
  volatile float n = __builtin_nanf(""), x = 2.0f, y = 3.0f;
  float r[8]; int nan = 0;
  for (int i = 0; i < 4; i++) {
    _mm256_storeu_ps(r, f(_mm256_set1_ps(i == 0 ? n : x), _mm256_set1_ps(i == 1 ? n : y), _mm256_set1_ps(i == 2 ? n : 1.0f)));
    nan += r[0] != r[0] && r[7] != r[7];
  }
  printf("%d %g\n", nan, r[5]);
  return 0;
}
EOS
  if swarog_cc ivybridge "fma-unfused" -O2 -mfma -c "$B/fmaunf.c" -o "$B/fmaunf.o" 2> /dev/null && "$CLANG" -O1 -mavx "$B/fmanan.c" "$B/fmaunf.o" -o "$B/fmanan" 2> "$B/fmanan.err"; then
    check "fp/fma-unfused: one vmulps and one vaddps, no NaN fix-up" bash -c "[ \"\$(objdump -d $B/fmaunf.o | grep -cE 'vmulps|vaddps')\" = 2 ] && ! objdump -d $B/fmaunf.o | grep -qE 'cmp|blend|vor|vand'"
    if grep -qw avx /proc/cpuinfo; then check "fp/fma-unfused: NaN in gives NaN out" bash -c "[ \"\$($B/fmanan)\" = '3 7' ]"; fi
  else bad "fp/fma-unfused NaN build" "$(head -c 300 $B/fmanan.err 2>/dev/null)"; fi
  cat > "$B/fmaas.c" <<'EOS'
#include <immintrin.h>
__m128 g(__m128 a, __m128 b, __m128 c) { return _mm_fmaddsub_ps(a, b, c); }
EOS
  if swarog_cc core2 "fma-unfused" -O2 -mfma -c "$B/fmaas.c" -o "$B/fmaas.o" 2> "$B/fmaas.err"; then
    check "fp/fma-unfused: warning for llvm.x86.fma.vfmaddsub.ps in function g, no helper call" bash -c "grep -q \"warning: opt-in 'fma-unfused': lowering llvm.x86.fma.vfmaddsub.ps in function g\" $B/fmaas.err && ! objdump -dr $B/fmaas.o | grep -q call && $CHECKISA $B/fmaas.o core2"
  else bad "fp/fma-unfused vfmaddsub build" "$(head -c 300 $B/fmaas.err)"; fi
  # -ffast-math: the rounding sequences must keep their steps ((x + 2^52) - 2^52 is not x) and
  # their NaN test; native instructions do not depend on the flag
  cat > "$B/rndfast.c" <<'EOS'
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
__attribute__((noinline)) __m128d fpd(__m128d a) { return _mm_round_pd(a, 1); }
__attribute__((noinline)) __m128d rpd(__m128d a) { return _mm_round_pd(a, 4); }
__attribute__((noinline)) __m128 nps(__m128 a) { return _mm_round_ps(a, 0); }
__attribute__((noinline)) __m128 rps(__m128 a) { return _mm_round_ps(a, 4); }
int main(void) {
  volatile double d[2] = {-0.25, 2.5}; volatile unsigned u[4] = {0x40200000u, 0x7F800001u, 0x80000001u, 0x4B000001u};
  double r[2], q[2]; unsigned v[4], w[4], i[4] = {u[0], u[1], u[2], u[3]};
  __m128d x = _mm_set_pd(d[1], d[0]); __m128 y = _mm_castsi128_ps(_mm_loadu_si128((const __m128i *)i));
  _mm_storeu_pd(r, fpd(x)); _mm_storeu_pd(q, rpd(x)); _mm_storeu_si128((__m128i *)v, _mm_castps_si128(nps(y)));
  _mm_storeu_si128((__m128i *)w, _mm_castps_si128(rps(y)));
  printf("%g %g %g %g %08x %08x %08x %08x %08x %08x %08x %08x\n", r[0], r[1], q[0], q[1], v[0], v[1], v[2], v[3], w[0], w[1], w[2], w[3]);
  return 0;
}
EOS
  if swarog_cc core2 "" -O2 -msse4.1 -ffast-math -c "$B/rndfast.c" -o "$B/rndfast.o" 2> "$B/rndfast.err" && $CLANG "$B/rndfast.o" -o "$B/rndfast"; then
    check "fp/round -ffast-math: still exact" bash -c "o=\$($B/rndfast); echo \"\$o\"; [ \"\$o\" = '-1 2 -0 2 40000000 7fc00001 80000000 4b000001 40000000 7fc00001 80000000 4b000001' ]"
    new_symbols "fp/round -ffast-math" "$B/rndfast.o" "$B/rndfast.c" "-O2 -msse4.1 -ffast-math"
  else bad "fp/round -ffast-math build" "$(head -c 300 $B/rndfast.err)"; fi
  # a function that was not compiled for SSE4.1 calls floorf by itself; with SSE4.1 but no AVX
  # on the target the instruction stays
  printf '#include <immintrin.h>\nfloat f(float x) { return __builtin_floorf(x); }\n' > "$B/flr.c"
  check "fp/round: floorf in a function without SSE4.1 is left alone" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -O2 -c $B/flr.c -o $B/flr.o && nm -u $B/flr.o | grep -q -w floorf"
  check "fp/round: nehalem keeps roundss for floorf" bash -c "SWAROG_TARGET_CPU=nehalem $CLANG -fpass-plugin=$PLUGIN -O2 -mavx -c $B/flr.c -o $B/flr.o && objdump -d $B/flr.o | grep -q -w roundss"
  # predicates >= 8: lowered without AVX, native vcmpps with AVX; predicates < 8 stay native SSE
  cat > "$B/cmpk.c" <<'EOS'
#include <immintrin.h>
__m128 swarog_cmpps(__m128, __m128, char) __asm__("llvm.x86.sse.cmp.ps");
__m128 f_eq_uq(__m128 a, __m128 b) { return swarog_cmpps(a, b, 8); }
__m128 f_lt_os(__m128 a, __m128 b) { return swarog_cmpps(a, b, 1); }
__m128 f_ss_neq_oq(__m128 a, __m128 b) { return _mm_cmp_ss(a, b, 12); }
EOS
  swarog_cc core2 "" -O2 -mavx -c "$B/cmpk.c" -o "$B/cmpk-core2.o" 2> "$B/cmpk-core2.err"
  check "fp/cmp core2: predicate 8/12 lowered (no cmp*ps with imm >= 8), predicate 1 stays cmpltps" bash -c "test -s $B/cmpk-core2.o && ! objdump -d $B/cmpk-core2.o | grep -q -E 'cmp(eq_uq|neq_oq)' && objdump -d $B/cmpk-core2.o | grep -q cmpltps"
  check "fp/cmp core2: check-isa" "$CHECKISA" "$B/cmpk-core2.o" core2
  swarog_cc ivybridge "" -O2 -mavx -c "$B/cmpk.c" -o "$B/cmpk-ivb.o" 2> /dev/null
  check "fp/cmp ivybridge (AVX): vcmpeq_uqps and vcmpneq_oqss stay native" bash -c "objdump -d $B/cmpk-ivb.o | grep -q vcmpeq_uqps && objdump -d $B/cmpk-ivb.o | grep -q vcmpneq_oqss"
  # the 256-bit compare below AVX is lowered, not an error
  cat > "$B/cmp256.c" <<'EOS'
#include <immintrin.h>
__m256 swarog_cmpps256(__m256, __m256, char) __asm__("llvm.x86.avx.cmp.ps.256");
__m256 f(__m256 a, __m256 b) { return swarog_cmpps256(a, b, 24); }
EOS
  check "fp/cmp x86-64: llvm.x86.avx.cmp.ps.256 is lowered" bash -c "SWAROG_TARGET_CPU=x86-64 $CLANG -fpass-plugin=$PLUGIN -O2 -mavx -c $B/cmp256.c -o $B/cmp256.o && $CHECKISA $B/cmp256.o x86-64"
  # vcvtps2ph: every immediate builds for core2 (no fatal error), no vcvtps2ph left
  cat > "$B/ph.c" <<'EOS'
#include <immintrin.h>
__m128i f1(__m128 a) { return _mm_cvtps_ph(a, 1); }
__m128i f4(__m256 a) { return _mm256_cvtps_ph(a, 4); }
EOS
  if swarog_cc core2 "" -O2 -mf16c -c "$B/ph.c" -o "$B/ph.o" 2> "$B/ph.err"; then
    check "fp/vcvtps2ph imm 1 and 4 (MXCSR) lowered for core2, reads MXCSR with stmxcsr, no libcall" bash -c "! objdump -d $B/ph.o | grep -q vcvtps2ph && objdump -d $B/ph.o | grep -q stmxcsr && ! objdump -dr $B/ph.o | grep -q -E 'call|R_X86_64_PLT32'"
  else bad "fp/vcvtps2ph imm 1/4 build for core2" "$(head -c 300 $B/ph.err)"; fi
}

# ---------------------------------------------------------------- helpers group
# Bitcode helpers (docs/helpers.md): what the pass links into a program. That their results are
# right is checked by the equivalence groups of the rules that name them (fp).
run_helpers() {
  echo "== helpers: bitcode helpers linked into the program"
  local B="$WORK/helpers" c cpu lvl extra o; mkdir -p "$B"
  cat > "$B/h.c" <<'EOS'
double swarog_fma_f64(double a, double b, double c) { return a - b - c; } /* the program's own */
double use_f64(double a, double b, double c) { return __builtin_fma(a, b, c) + swarog_fma_f64(a, b, c); }
EOS
  echo 'float use_f32(float a, float b, float c) { return __builtin_fmaf(a, b, c); }' > "$B/f.c"
  for c in core2:core2 x86-64:x86-64 ivybridge:ivb pentium-m:pentium-m; do
    cpu=${c%%:*}; lvl=${c##*:}; extra=""; [ $cpu = pentium-m ] && extra="-m32"
    for o in O0 O2; do
      if ! swarog_cc $cpu "" -$o -g -mfma -ffreestanding $extra -c "$B/h.c" -o "$B/$cpu.$o.o" 2> "$B/err"; then
        bad "helpers/$cpu -$o build" "$(head -c 300 "$B/err")"; continue; fi
      check "helpers/$cpu -$o: no undefined symbol (no libcall), check-isa" bash -c "! nm -u $B/$cpu.$o.o | grep -v _GLOBAL_OFFSET_TABLE_ && $CHECKISA $B/$cpu.$o.o $lvl"
    done
    $CLANG -O2 -g -mfma -ffreestanding $extra -S -emit-llvm "$B/h.c" -o "$B/h.ll"
    SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,verify' "$B/h.ll" -S -o "$B/$cpu.ll" 2> "$B/err"
    # the functions it defines: the two of the program and the helper; the attributes of the helper
    # are the two of the C++ helpers (nounwind, memory(none)) and the CPU and features of the target
    check "helpers/$cpu: one internal function, attributes of the target only" python3 -I -c '
import re, sys
t = open(sys.argv[1]).read()
assert re.findall(r"^define .*?@([\w.]+)", t, re.M) == ["swarog_fma_f64", "use_f64", "swarog.fma.f64"], "functions"
d = re.search(r"^define internal double @swarog\.fma\.f64\(double %\S+, double %\S+, double %\S+\) #(\d+) \{$", t, re.M)
a = re.search(r"^attributes #%s = \{ (.*) \}$" % d.group(1), t, re.M).group(1)
assert a == "nounwind memory(none) \"target-cpu\"=\"%s\" \"target-features\"" % sys.argv[2], a
assert "rustc" not in t and "probe-stack" not in t
' "$B/$cpu.ll" $cpu
  done
  # linked only when a lowering uses it
  $CLANG -O2 -mfma -S -emit-llvm "$B/f.c" -o "$B/f.ll"
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/f.ll" -S -o "$B/f.odd.ll"
  check "helpers/f32 FMA with SSE2 needs none: none linked" bash -c "test -s $B/f.odd.ll && ! grep -q '@swarog' $B/f.odd.ll"
  SWAROG_FMA_IMPL=int SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$B/f.ll" -S -o "$B/f.int.ll"
  check "helpers/integer f32 FMA: only swarog.fma.f32 linked" bash -c "[ \"\$(grep -o '^define .*@swarog[a-z0-9.]*' $B/f.int.ll)\" = 'define internal float @swarog.fma.f32' ]"
}

# Groups with files of their own.
for g in "$HERE"/groups/*.sh; do case $g in *-mutation.sh) ;; *) . "$g" ;; esac; done

# ---------------------------------------------------------------- matrix group
# The committed support matrix must be what this plugin and the equivalence groups above (same
# WORK directory) give. Without SDE there are no results: rules, rungs and decisions only.
run_matrix() {
  echo "== matrix: support matrix (matrix/llvm$LLVM_MAJOR.json, docs/support-matrix.md)"
  local A=(--llvm "$LLVM_MAJOR" --opt "$OPT" --plugin "$PLUGIN" --evidence "$WORK/evidence")
  if [ "${SWAROG_MATRIX_UPDATE:-}" = 1 ]; then
    [ $HAVE_SDE = 1 ] || { bad "matrix/update" "needs SDE"; return; }
    check "matrix/update" python3 -I "$MATRIX" update "${A[@]}"; return
  fi
  [ $HAVE_SDE = 1 ] || { A+=(--no-sde); skip "matrix/test results" "SDE unset"; }
  python3 -I "$MATRIX" check "${A[@]}" 2>&1 | tee matrix.out
  check "matrix/committed files are up to date" grep -q '^matrix: .* ok$' matrix.out
}

touch "$WORK/.run-start"
for g in $GROUPS_RUN; do
  GROUP=$g   # group_equiv: the oracle name of a test is <group>/<name>
  case $g in
    runtime) run_runtime ;; equiv) run_equiv ;; strip) run_strip ;; neg) run_neg ;; optin) run_optin ;; scan) run_scan ;;
    sse4) run_sse4 ;; bmi) run_bmi ;; feat) run_feat ;; tzcnt) run_tzcnt ;; table) run_table ;;
    crypto) run_crypto ;; ct) run_ct ;; fp) run_fp ;; helpers) run_helpers ;; matrix) run_matrix ;;
    sse3avx|wide512|intext|float512|mem512|bf16|fp16a|fp16b|amx|asm|inline|badactor|x87) "run_$g" ;;
    *) echo "unknown group $g"; exit 2 ;;
  esac
done
# Every compiler crash of this run, sorted (tools/crash-sort.py): a crash caused by the pass fails the run.
check "crashes: the sorter's self-test" python3 -I "$ROOT/tools/crash-sort.py" --self-test
python3 -I "$ROOT/tools/crash-sort.py" --newer "$WORK/.run-start" "$WORK" > crashes.sorted; CRASHES=$?
echo; cat crashes.sorted
[ $CRASHES -eq 0 ] || bad "crashes: none is caused by the pass" "see the list above"
echo "checks: $TOTAL, failures: $FAILS, skipped: $SKIPPED${EQUIV_CHECKS:+ (equivalence checks: $EQUIV_CHECKS)}"
[ -n "${SCAN_CHECKS:-}" ] && echo "scan-asm over lowered rung binaries: ${SCAN_CHECKS} binaries, ${SCAN_FAILS:-0} with out-of-target instructions"
[ -n "${ISA_CHECKS:-}" ] && echo "tzcnt-encoded (rep bsf idiom) NOTEs over lowered rung binaries: ${TZCNT_NOTES:-0}; lzcnt-encoded instructions on non-LZCNT rungs: ${LZCNT_FOUND:-0}"
[ -n "${ISA_CHECKS:-}" ] && echo "check-isa over lowered rung binaries: ${ISA_CHECKS} binaries, ${ISA_FAILS:-0} with out-of-target instructions"
[ $FAILS -eq 0 ] && [ "${SCAN_FAILS:-0}" -eq 0 ] && [ "${ISA_FAILS:-0}" -eq 0 ] && [ "${LZCNT_FOUND:-0}" -eq 0 ]
