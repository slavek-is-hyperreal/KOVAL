# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group badactor: findings of the adversarial reviews (docs/development.md). A test here fails until its
# finding is fixed. Mutations: badactor-mutation.sh. Sourced by run-tests.sh.
ba_implied_builds() { # <output without suffix>
  SWAROG_TARGET_CPU=x86-64 SWAROG_TARGET_FEATURES=+avx $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -S "$HERE/badactor_implied.ll" -o "$1.ll" &&
    $LLC "$1.ll" -o "$1.s" && grep -q vpshufb "$1.s" && grep -q vroundps "$1.s"
}
ba_attrs() { # <file> <function>: the attribute line of a function
  local n; n=$(sed -nE "s/^define .*@$2\\(.* #([0-9]+) .*/\\1/p" "$1"); [ -n "$n" ] && grep "^attributes #$n " "$1"
}
ba_implied_exact() {
  local w p; w=$(ba_attrs "$1.ll" without) && p=$(ba_attrs "$1.ll" plain) || return 1
  grep -q -- '-ssse3' <<<"$w" && ! grep -qE '[+](ssse3|sse4|avx)' <<<"$w" && ! grep -qE '[+](sse3|ssse3|sse4|avx)' <<<"$p"
}
ba_undef_table() { # <cpu> <output>
  SWAROG_TARGET_CPU=$1 $OPT -load-pass-plugin="$PLUGIN" "-passes=swarog-lower,default<O2>" -S "$HERE/badactor_shuffle_undef.ll" -o "$2" &&
    [ "$(grep -c '^  ret ' "$2")" = 4 ] && ! grep '^  ret ' "$2" | grep -E 'poison|undef'
}
run_badactor() {
  echo "== badactor: findings of the adversarial reviews"
  local B="$WORK/badactor" cpu o
  mkdir -p "$B"
  # 1.1 rounding in the current direction of constants must follow the MXCSR of the run
  if [ $HAVE_SDE = 1 ] && $CLANG -O2 -mavx2 "$HERE/badactor_const.c" -o "$B/const.n" && sde -hsw "$B/const.n" > "$B/const.n.txt"; then
    for cpu in x86-64 core2 ivybridge; do for o in O0 O2; do
      check "badactor/1.1 constant operands, current direction: $cpu -$o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -$o -mavx2 $HERE/badactor_const.c -o $B/const.x && $SDE -hsw -- $B/const.x > $B/const.x.txt && cmp $B/const.n.txt $B/const.x.txt"
    done; done
  else skip "badactor/1.1 constant operands" "SDE unset or the oracle failed"; fi
  # 1.2 AVX512-VNNI code on x86-64 plus a feature list with AVX-VNNI (as the server names a target)
  check "badactor/1.2 AVX512-VNNI code on x86-64 +avxvnni compiles" bash -c "SWAROG_TARGET_CPU=x86-64 SWAROG_TARGET_FEATURES=+avx,+avx2,+avxvnni $CLANG -fpass-plugin=$PLUGIN -O2 -mavx512vnni -mavx512vl -c $HERE/badactor_vnni.c -o $B/vnni.o"
  # 1.8 a function that names +avx2 alone (rustc 1.81), the target as a feature list
  check "badactor/1.8 implied features on x86-64 +avx: the functions compile" ba_implied_builds "$B/implied"
  check "badactor/1.8 implied features: nothing against the function's own minus, nothing for a plain function" ba_implied_exact "$B/implied"
  # 1.9 undefined elements of a shuffle table that no index selects
  for cpu in nocona core2; do
    check "badactor/1.9 run-time shuffles of a partly undefined table: $cpu" ba_undef_table $cpu "$B/undef.ll"
  done
  # 1.3 a feature taken away from a named CPU must not come back
  check "badactor/1.3 haswell with -avx2: no AVX2 instruction" bash -c "SWAROG_TARGET_CPU=haswell SWAROG_TARGET_FEATURES=-avx2 $CLANG -fpass-plugin=$PLUGIN -O2 -mavx2 -c $HERE/badactor_minus.c -o $B/minus.o && $CHECKISA $B/minus.o ivb"
  # 1.4 the backend must finish (LLVM 18)
  for cpu in x86-64 core2; do
    check "badactor/1.4 rndscale of constants: the compiler finishes, $cpu" timeout 30 env SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin="$PLUGIN" -O2 -mavx512f -mavx512vl -c "$HERE/badactor_loop.c" -o "$B/loop.o"
  done
  # 1.5 minimum and maximum under DAZ
  if [ $HAVE_SDE = 1 ] && $CLANG -O2 -mavx "$HERE/badactor_minmax.c" -o "$B/mm.n" && sde -ivb "$B/mm.n" > "$B/mm.n.txt"; then
    for o in O0 O2; do
      check "badactor/1.5 256-bit min and max under DAZ: x86-64 -$o" bash -c "SWAROG_TARGET_CPU=x86-64 $CLANG -fpass-plugin=$PLUGIN -$o -mavx $HERE/badactor_minmax.c -o $B/mm.x && $SDE -ivb -- $B/mm.x > $B/mm.x.txt && cmp $B/mm.n.txt $B/mm.x.txt"
    done
  else skip "badactor/1.5 min and max under DAZ" "SDE unset or the oracle failed"; fi
  # 1.7 -ffast-math must not take NaN and -0 away from a lowered instruction
  group_equiv fast "$HERE/badactor_fast.c" "-ffast-math -mavx512f -mavx512vl -mavx512dq -Wall" -skx \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "x86-64-O2|x86-64|-O2|-p4p" "ivb-O3|ivybridge|-O3|-ivb" "hsw-O2|haswell|-O2|-hsw"
  # 1.6 wide vectors as variable arguments (the program checks itself: exit 0)
  for cpu in x86-64 core2; do for o in O0 O2; do
    check "badactor/1.6 256-bit variable arguments: $cpu -$o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -$o -mavx2 $HERE/badactor_vararg.c -o $B/va.x && $B/va.x"
    check "badactor/1.6 512-bit variable arguments: $cpu -$o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -$o -mavx512f $HERE/badactor_vararg.c -o $B/va5.x && $B/va5.x"
  done; done
  if [ $HAVE_SDE = 1 ]; then
    for cpu in ivybridge haswell; do for o in O0 O2; do
      check "badactor/1.6 512-bit variable arguments: $cpu -$o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -$o -mavx512f $HERE/badactor_vararg.c -o $B/va6.x && $SDE -hsw -- $B/va6.x"
    done; done
  else skip "badactor/1.6 variable arguments on ivybridge and haswell" "SDE unset"; fi
  # the same on i386
  if echo 'int main(void){return 0;}' > "$B/m32.c" && $CLANG -m32 "$B/m32.c" -o "$B/m32.x" 2> /dev/null; then
    for w in "-mavx2" "-mavx512f"; do for o in O0 O2; do
      check "badactor/1.6 variable arguments, i386 pentium-m $w -$o" bash -c "SWAROG_TARGET_CPU=pentium-m $CLANG -m32 -fpass-plugin=$PLUGIN -$o $w $HERE/badactor_vararg.c -o $B/va32.x && $B/va32.x"
    done; done
  else skip "badactor/1.6 variable arguments, i386" "no 32-bit C library"; fi
  badactor_round2
}

# Second review (mem512 and bf16). The programs check themselves (exit 0), so no oracle is needed.
badactor_round2() {
  local B="$WORK/badactor" cpu o c n
  # ba2_run <label> <cpu> <-O> <flags> <src>: natively, on haswell and ivybridge under SDE
  ba2_run() {
    local label="$1: $2 $3"; local x="$B/ba2.x"
    local run="$x" chip=""
    case $2 in haswell) chip=-hsw;; ivybridge) chip=-ivb;; esac
    if [ -n "$chip" ]; then
      [ $HAVE_SDE = 1 ] || { skip "$label" "SDE unset"; return; }
      run="$SDE $chip -- $x"
    fi
    check "$label" bash -c "SWAROG_TARGET_CPU=$2 $CLANG -fpass-plugin=$PLUGIN $3 -w $4 $5 -o $x && timeout 120 $run"
  }
  for cpu in core2 x86-64 haswell; do for o in -O0 -O1 -O2; do
    ba2_run "badactor/2.1 sign operations on the bits of a __bf16" $cpu $o "" "$HERE/badactor2_sign.c"
    ba2_run "badactor/2.2 gather and scatter from one object into another" $cpu $o "-mavx512f" "$HERE/badactor2_gather.c"
  done; done
  for cpu in core2 haswell; do for o in -O0 -O2; do
    ba2_run "badactor/2.10 gather and scatter with a null base" $cpu $o "-mavx512f" "$HERE/badactor2_null.c"
  done; done
  for cpu in core2 haswell; do
    ba2_run "badactor/2.8 integer tests on the bits of a __bf16, -ffinite-math-only" $cpu -O2 "-ffinite-math-only" "$HERE/badactor2_class.c"
    ba2_run "badactor/2.8 integer tests on the bits of a __bf16, -fdenormal-fp-math" $cpu -O2 "-fdenormal-fp-math=preserve-sign" "$HERE/badactor2_class.c"
  done
  for cpu in core2 ivybridge haswell; do
    ba2_run "badactor/2.9 __bf16 and _Float16 values in one function" $cpu -O2 "" "$HERE/badactor2_mixed.c"
  done
  for o in -O0 -O2; do
    ba2_run "badactor/2.2 AVX2 gather from one object into another" core2 $o "-mavx2 -DAVX2_ONLY" "$HERE/badactor2_gather.c"
  done
  if $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; then
    check "badactor/2.1 sign operations on the bits of a __bf16: i386 pentium-m -O2" bash -c "SWAROG_TARGET_CPU=pentium-m $CLANG -m32 -msse2 -DSWAROG_NOLIBC -fpass-plugin=$PLUGIN -O2 -w -c $HERE/badactor2_sign.c -o $B/sign32.o && ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/sign32.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/sign32.x && $B/sign32.x"
  else skip "badactor/2.1 sign operations, i386" "no 32-bit C library"; fi
  # 2.3 optimized bitcode with masked loads and stores of bf16 vectors, then SWARog (README: "On IR or bitcode")
  if $CLANG -O2 -march=skylake-avx512 -mavx512bf16 -emit-llvm -c "$HERE/badactor2_masked.c" -o "$B/masked.bc" 2> "$B/masked.err" &&
     $OPT -S "$B/masked.bc" -o - | grep -q 'llvm.masked.*bf16'; then
    for cpu in core2 x86-64; do
      check "badactor/2.3 masked moves of bf16 vectors in bitcode: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 -w $B/masked.bc -o $B/masked.x && $B/masked.x"
    done
  else bad "badactor/2.3 masked moves of bf16 vectors in bitcode" "no masked bf16 access in the bitcode: $(head -c 200 "$B/masked.err")"; fi
  if $CLANG -O2 -w "$HERE/badactor2_masked23.c" -o "$B/masked23.n" 2> /dev/null; then
    ba2_run "badactor/2.3 masked load and store builtins on bf16 vectors" core2 -O2 "" "$HERE/badactor2_masked23.c"
  else skip "badactor/2.3 masked load and store builtins on bf16 vectors" "clang $LLVM_MAJOR has none"; fi
  for cpu in sierraforest arrowlake lunarlake; do for o in -O0 -O2; do
    check "badactor/2.4 masked bf16 conversions and a splat compile for $cpu $o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN $o -mavx512f -mavx512bw -mavx512vl -mavx512bf16 -c $HERE/badactor2_nemask.c -o $B/nemask.o"
  done; done
  for cpu in core2 haswell; do
    check "badactor/2.5 a bf16 vector as an inline asm operand: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 -mavx512bf16 -mavx512vl -c $HERE/badactor2_asm.c -o $B/asm.o"
  done
  # 2.6 what the native build takes must not be refused
  for c in 1 2 3 4 5; do
    local XF="-O2"; [ $c = 4 ] && XF="-O2 -ffp-model=strict"
    n="badactor/2.6 plain __bf16 code is not refused, case $c"
    if ! $CLANG $XF -w -DCASE=$c -c "$HERE/badactor2_refused.c" -o "$B/refused.n.o" 2> /dev/null; then
      skip "$n" "the native build of LLVM $LLVM_MAJOR refuses it too"; continue
    fi
    check "$n" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN $XF -w -DCASE=$c -c $HERE/badactor2_refused.c -o $B/refused.o"
  done
  check "badactor/2.7 half to float under -ffp-model=strict: no library call" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -O2 -ffp-model=strict -mavx512f -c $HERE/badactor2_strict.c -o $B/strict.o && ! nm -u $B/strict.o | grep ."
  # Third review (the fixes of the second one)
  for cpu in core2 haswell; do for c in 1 2; do
    check "badactor/3.1 inline asm with a bf16 vector and a second output, case $c: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 -mavx512bf16 -mavx512vl -DCASE=$c -c $HERE/badactor3_asm.c -o $B/asm3.o"
  done; done
  for c in 1 2 3 4; do
    n="badactor/3.2 strict conversions of integers and __bf16, case $c"
    if ! $CLANG -O2 -ffp-model=strict -w -DCASE=$c -c "$HERE/badactor3_strict.c" -o "$B/strict3.n.o" 2> /dev/null; then
      skip "$n" "the native build of LLVM $LLVM_MAJOR refuses it too"; continue
    fi
    check "$n" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -O2 -ffp-model=strict -w -DCASE=$c -c $HERE/badactor3_strict.c -o $B/strict3.o"
  done
  if $CLANG -O0 -w -fsanitize=memory "$HERE/badactor3_msan.c" -o "$B/msan.n" 2> /dev/null && "$B/msan.n" 2> /dev/null; then
    ba2_run "badactor/3.3 a struct of __bf16 with an unset member under MemorySanitizer" core2 -O0 "-fsanitize=memory" "$HERE/badactor3_msan.c"
  else skip "badactor/3.3 MemorySanitizer" "no runtime, or the native program does not run"; fi
  for cpu in sierraforest arrowlake lunarlake; do for o in -O0 -O2; do
    check "badactor/3.4 the target's own vcvtneps2bf16 stays: $cpu $o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN $o -mavx2 -mavxneconvert -c $HERE/badactor3_ne.c -o $B/ne3.o"
  done; done
  # 6.1 half values for a 32-bit target without SSE2: lowered to integer bitcode helpers returning i16 (eax)
  local k have32=0
  $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ] && have32=1
  for k in 1 2 3 4 5 6 7 8 9; do for o in "-mf16c" "-msse2 -frounding-math"; do
    check "badactor/6.1 computed half without SSE2, case $k: $o" bash -c "SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -w -fpass-plugin=$PLUGIN -O2 -fno-math-errno $o -DCASE=$k -DRUN_CASE -c $HERE/badactor6_nosse2.c -o $B/n6.o 2> $B/n6.err && ! nm -u $B/n6.o | grep -q -E '__(trunc|extend)[a-z]*hf|__gnu_h2f_ieee' && ( [ $have32 = 0 ] || ( ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/n6.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/n6.x && timeout 60 $B/n6.x ) )"
  done; done
  # what was already allowed there is still right: extensions, compares, moves, and the F16C intrinsics
  if [ $have32 = 1 ]; then
    check "badactor/6.1 F16C intrinsics and extensions of a half on a target without SSE2" bash -c "SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -w -fpass-plugin=$PLUGIN -O2 -mf16c -DCASE=0 -c $HERE/badactor6_nosse2.c -o $B/n6.o 2> $B/n6.err && ! nm -u $B/n6.o | grep -q -E '__(trunc|extend)[a-z]*hf|__gnu_h2f_ieee' && ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/n6.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/n6.x && timeout 60 $B/n6.x"
    local direct="-DDIRECT_HALF -Xclang -ffloat16-excess-precision=none" # clang calculates in float otherwise
    for o in "-mf16c" "-msse2 -frounding-math -DNO_IR_MINMAX" "-mf16c $direct" "-msse2 -frounding-math -DNO_IR_MINMAX $direct"; do
      check "badactor/6.1 independent reference test (quick) without SSE2: $o" bash -c "SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -DSWAROG_NOLIBC -w -fpass-plugin=$PLUGIN -O2 -fno-math-errno $o -c $HERE/half_nosse2_ref.c -o $B/hr6.o 2> $B/hr6.err && ! nm -u $B/hr6.o | grep -q -E '__(trunc|extend)[a-z]*(hf|bf)|__gnu_h2f_ieee' && ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/hr6.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/hr6.x && timeout 120 $B/hr6.x quick"
    done
  else skip "badactor/6.1 F16C intrinsics and reference test without SSE2" "no 32-bit C library"; fi
  badactor_fp16
  badactor_review5
}

# Fourth review: AVX512-FP16. The programs check themselves (exit 0), so no oracle is needed.
badactor_fp16() {
  local B="$WORK/badactor" cpu o x f run
  for cpu in core2 haswell; do for o in "" "-frounding-math" "-ffp-model=strict"; do
    run="$B/f4.x"
    if [ $cpu = haswell ]; then [ $HAVE_SDE = 1 ] || { skip "badactor/4.1 half fma: $cpu $o" "SDE unset"; continue; }; run="$SDE -hsw -- $B/f4.x"; fi
    check "badactor/4.1 half fused multiply-add rounds once: $cpu ${o:-default flags}" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 $o -w -mavx512fp16 $HERE/badactor4_strictfma.c -o $B/f4.x -lm && timeout 60 $run"
  done; done
  for o in "" "-frounding-math"; do
    check "badactor/4.2 half results follow MXCSR: x86-64 core2 ${o:-default flags}" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -O2 $o -w -mavx512fp16 -mavx512vl $HERE/badactor4_strict32.c -o $B/r4.x && timeout 60 $B/r4.x"
    # the library functions are what a build for another run-time library would call
    check "badactor/4.2 no conversion function of the run-time library: core2 ${o:-default flags}" bash -c "nm -u $B/r4.x | grep -E '__(trunc|extend)[a-z]*hf' && exit 1 || exit 0"
    if $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; then
      check "badactor/4.2 half results follow MXCSR: i386 pentium-m ${o:-default flags}" bash -c "SWAROG_TARGET_CPU=pentium-m $CLANG -m32 -DSWAROG_NOLIBC -fpass-plugin=$PLUGIN -O2 $o -w -mavx512fp16 -mavx512vl -c $HERE/badactor4_strict32.c -o $B/r4.o && ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/r4.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/r4.x32 && timeout 60 $B/r4.x32"
    else skip "badactor/4.2 i386 ${o:-default flags}" "no 32-bit C library"; fi
  done
  for cpu in core2 haswell; do
    check "badactor/4.3 a vector of _Float16 as an inline asm operand: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 -mavx512fp16 -mavx512vl -c $HERE/badactor4_asm.c -o $B/asm4.o"
  done
  for cpu in core2 ivybridge haswell; do for o in "" "-frounding-math"; do
    run="$B/u4.x"
    case $cpu in ivybridge) x=-ivb;; haswell) x=-hsw;; *) x="";; esac
    if [ -n "$x" ]; then [ $HAVE_SDE = 1 ] || { skip "badactor/4.4 unsigned to half: $cpu $o" "SDE unset"; continue; }; run="$SDE $x -- $B/u4.x"; fi
    check "badactor/4.4 unsigned integers to half: $cpu ${o:-default flags}" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN -O2 $o -w -mavx512fp16 -mavx512vl $HERE/badactor4_unsigned.c -o $B/u4.x -lm && timeout 60 $run"
  done; done
  for cpu in core2 nehalem x86-64; do for o in -O0 -O2; do
    check "badactor/4.5 half 0/0 in lanes known to be zero: $cpu $o" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin=$PLUGIN $o -w -mavx512fp16 -mavx512vl $HERE/badactor4_zerodiv.c -o $B/z4.x -lm && timeout 60 $B/z4.x"
  done; done
}

# Fifth review: AMX and the repairs of AVX512-FP16. The numbers are those of its report. No test: 5.6 (no fault,
# docs/stage5c-fp16b.md), 5.11 (IR that LLVM's verifier refuses), 5.12 (the kernel has no such flags), 5.13
# (documented); 5.8 is in amx_state.c.
badactor_review5() {
  local B="$WORK/badactor" cpu o x f run n k L32="/usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1" M32="-m32 -DSWAROG_NOLIBC"
  local FE="-w -mavx512fp16 -mavx512vl -mavx512bw -mavx512dq -I$HERE" HAVE32=0
  $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ] && HAVE32=1
  # ba5 <label> <cpu> <flags> <source>: compile, link and run; the program checks itself
  ba5() {
    run="$B/ba5.x"; case $2 in ivybridge) x=-ivb ;; haswell) x=-hsw ;; skylake-avx512) x=-skx ;; *) x="" ;; esac
    if [ -n "$x" ]; then [ $HAVE_SDE = 1 ] || { skip "$1: $2 $3" "SDE unset"; return; }; run="$SDE $x -- $B/ba5.x"; fi
    if [[ $3 == *-m32* ]]; then
      [ $HAVE32 = 1 ] || { skip "$1: $2 $3" "no 32-bit C library"; return; }
      check "$1: $2 $3" bash -c "SWAROG_TARGET_CPU=$2 $CLANG -fpass-plugin=$PLUGIN $FE $3 -c $4 -o $B/ba5.o && ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/ba5.o $B/start32.o $L32 -o $B/ba5.x && timeout 60 $run"
    else check "$1: $2 $3" bash -c "SWAROG_TARGET_CPU=$2 $CLANG -fpass-plugin=$PLUGIN $FE $3 $4 -o $B/ba5.x -lm && timeout 60 $run"; fi
  }
  for o in -O0 -O2 "-O2 -frounding-math"; do
    for cpu in core2 haswell; do ba5 "badactor/5.1 a known float denormal to half under DAZ" $cpu "$o -DCASE=1" "$HERE/badactor5_half.c"; done
    ba5 "badactor/5.1 a known float denormal to half under DAZ" pentium-m "$o $M32 -DCASE=1" "$HERE/badactor5_half.c"
    for cpu in core2 nehalem ivybridge; do ba5 "badactor/5.5 rint of a half follows MXCSR" $cpu "$o -fno-math-errno -DCASE=5" "$HERE/badactor5_half.c"; done
    ba5 "badactor/5.5 rint of a half follows MXCSR" pentium-m "$o $M32 -fno-math-errno -DCASE=5" "$HERE/badactor5_half.c"
  done
  for cpu in core2 haswell; do for o in -O0 -O2; do
    ba5 "badactor/5.2 reductions see every element" $cpu "$o -DCASE=2" "$HERE/badactor5_half.c"
  done; done
  check "badactor/5.2 sums and products see every element: core2" bash -c "SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower $HERE/badactor5_reduce.ll -o $B/red.bc && $LLC -O2 -mcpu=core2 -filetype=obj -relocation-model=pic $B/red.bc -o $B/red.o && $CLANG $HERE/badactor5_reduce.c $B/red.o -o $B/red.x -lm && $B/red.x"
  # 5.3 was no fault: avx512fp16 implies f16c through avx512f (LLVM's X86.td). IR that names only the first
  for o in "" "-frounding-math"; do for f in zerodiv strict32; do for cpu in core2 pentium-m; do
    [ $cpu = pentium-m ] && { [ $f = strict32 ] && [ $HAVE32 = 1 ] || continue; }
    x=""; run="$CLANG -O2 $B/f5.o -o $B/f5.x -lm"
    [ $cpu = pentium-m ] && { x="$M32"; run="ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/f5.o $B/start32.o $L32 -o $B/f5.x"; }
    check "badactor/5.3 FP16 without F16C in the features, $f: $cpu $o" bash -c "$CLANG $FE $x $o -O2 -Xclang -disable-llvm-passes -S -emit-llvm $HERE/badactor4_$f.c -o $B/f5.ll && sed -i 's/+f16c,//' $B/f5.ll && ! grep -q '+f16c' $B/f5.ll && SWAROG_TARGET_CPU=$cpu $CLANG $x -O2 -w -fpass-plugin=$PLUGIN -c $B/f5.ll -o $B/f5.o && ! nm -u $B/f5.o | grep -E '__(trunc|extend)[a-z]*hf' && $run && $B/f5.x"
  done; done; done
  # the question of the review's last chapter: 0/0 where the backend divides
  for cpu in ivybridge haswell skylake-avx512; do ba5 "badactor/5.15 half 0/0 on targets with F16C" $cpu -O2 "$HERE/badactor4_zerodiv.c"; done
  # 5.4 without SSE2: code compiled for AVX512-FP16 is refused, not left to the library; other half code is computed with integers
  for f in strictfma strict32; do
    check "badactor/5.4 FP16 for a target without SSE2 is refused: $f" bash -c "SWAROG_TARGET_CPU=pentium3 $CLANG $M32 -fpass-plugin=$PLUGIN $FE -O2 -c $HERE/badactor4_$f.c -o $B/n5.o 2> $B/n5.err; [ \$? != 0 ] && grep -q 'swarog: cannot lower.*SSE2' $B/n5.err"
  done
  check "badactor/5.4 plain half code compiled for AVX512-FP16, for a target without SSE2, is refused" bash -c "echo 'void f(_Float16 *a, _Float16 *b) { *a = *a / *b; }' | SWAROG_TARGET_CPU=pentium3 $CLANG -x c -m32 -fpass-plugin=$PLUGIN -O2 -mavx512fp16 -c - -o $B/n5.o 2> $B/n5.err; [ \$? != 0 ] && grep -q 'swarog: cannot lower.*SSE2' $B/n5.err"
  check "badactor/5.4 other half code for a target without SSE2 calls no library" bash -c "echo 'void f(_Float16 *a, _Float16 *b) { *a = *a / *b; }' | SWAROG_TARGET_CPU=pentium3 $CLANG -x c -m32 -fpass-plugin=$PLUGIN -O2 -msse2 -c - -o $B/n5.o 2> $B/n5.err && ! nm -u $B/n5.o | grep -q -E '__(trunc|extend)[a-z]*hf|__gnu_h2f_ieee'"
  # 5.7 the runtime keeps to what each caller may use
  check "badactor/5.7 AMX runtime on a CPU without its AVX2" bash -c "SWAROG_TARGET_CPU=haswell SWAROG_TARGET_FEATURES=-avx2,-fma,-bmi,-bmi2,-lzcnt,-movbe $CLANG -fpass-plugin=$PLUGIN -O2 -w -mamx-tile -mamx-int8 -mamx-bf16 -mamx-fp16 -I$HERE -c $HERE/amx_fp.c -o $B/m5.o && $CHECKISA $B/m5.o ivb"
  check "badactor/5.7 AMX in a function that forbids AVX" bash -c "SWAROG_TARGET_CPU=ivybridge $CLANG -fpass-plugin=$PLUGIN -O2 -w -DCASE=7 -mamx-tile -mamx-int8 -S -emit-llvm $HERE/badactor5_amx.c -o $B/m5.ll && python3 -I $HERE/badactor5_noavx.py $B/m5.ll"
  # 5.9 the shape of __tile_zero, as under SDE
  if [ $HAVE_SDE = 1 ] && $CLANG -O2 -w -DCASE=9 -mamx-tile "$HERE/badactor5_amx.c" -o "$B/z5.n" 2> "$B/z5.err" &&
     SWAROG_TARGET_CPU=x86-64 $CLANG -fpass-plugin="$PLUGIN" -O2 -w -DCASE=9 -mamx-tile "$HERE/badactor5_amx.c" -o "$B/z5.l" 2>> "$B/z5.err"; then
    for k in "16 64" "1 4" "3 62" "17 64" "16 65" "16 68" "0 0" "0 64" "16 0"; do
      sde -spr "$B/z5.n" $k > "$B/z5.out" 2>&1; n=$?
      if grep -q '#GP' "$B/z5.out"; then n=139; elif grep -q '#UD' "$B/z5.out"; then n=132; fi
      check "badactor/5.9 __tile_zero of shape $k: status $n" bash -c "{ $B/z5.l $k; } 2> /dev/null; r=\$?; echo status \$r; [ \$r = $n ]"
    done
  elif [ $HAVE_SDE = 1 ]; then bad "badactor/5.9 build" "$(head -c 200 "$B/z5.err")"; else skip "badactor/5.9 __tile_zero shapes" "SDE unset"; fi
  for f in tiles fp state fault; do
    check "badactor/5.10 AMX with -frounding-math compiles: $f" bash -c "SWAROG_TARGET_CPU=x86-64 $CLANG -fpass-plugin=$PLUGIN -O2 -w -frounding-math -mamx-tile -mamx-int8 -mamx-bf16 -mamx-fp16 -I$HERE -c $HERE/amx_$f.c -o $B/m5.o"
  done
  for cpu in core2 haswell; do
    check "badactor/5.14 half vectors in inline asm inside try: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -x c++ -fexceptions -fnon-call-exceptions -fpass-plugin=$PLUGIN $FE -DCASE=1 $([ $cpu = haswell ] && echo -DWIDE) -O2 -c $HERE/badactor5_asm.cpp -o $B/a5.o"
    check "badactor/5.14 half vectors in asm goto: $cpu" bash -c "SWAROG_TARGET_CPU=$cpu $CLANG -x c++ -fpass-plugin=$PLUGIN $FE -DCASE=2 -O2 -c $HERE/badactor5_asm.cpp -o $B/a5.o"
    for o in -O0 -O2; do ba5 "badactor/5.14 the results of such an asm on every edge" $cpu "$o -x c++ -fexceptions -fnon-call-exceptions" "$HERE/badactor5_asmrun.cpp -lstdc++"; done
  done
  # 6.2 operations that only move or flip bits
  for o in -O0 -O2 "-O2 -frounding-math -DQUIETS"; do
    for cpu in core2 ivybridge haswell; do ba5 "badactor/6.2 moves and sign operations keep the bits of a half" $cpu "$o" "$HERE/badactor6_moves.c"; done
    ba5 "badactor/6.2 moves and sign operations keep the bits of a half" pentium-m "$o $M32" "$HERE/badactor6_moves.c"
  done
  # link-time optimization runs InstCombine again, without the plugin
  check "badactor/6.2 the same after a second optimizer" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN $FE -O2 -emit-llvm -c $HERE/badactor6_moves.c -o $B/mv.bc && $OPT -O2 $B/mv.bc -o $B/mv2.bc && $CLANG -O2 $B/mv2.bc -o $B/mv.x -lm && $B/mv.x"
}
