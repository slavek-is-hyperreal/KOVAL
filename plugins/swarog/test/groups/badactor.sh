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
  # 6.1 half values for a 32-bit target without SSE2: a library result would be read from the wrong register
  local k why="needs SSE2 on the target"
  for k in 1 2 3 4 5 6 7 8 9; do for o in "-mf16c" "-msse2 -frounding-math"; do
    check "badactor/6.1 a computed half on a target without SSE2 is refused, case $k: $o" bash -c "SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -w -fpass-plugin=$PLUGIN -O2 -fno-math-errno $o -DCASE=$k -c $HERE/badactor6_nosse2.c -o $B/n6.o 2> $B/n6.err; [ \$? != 0 ] && grep -q '$why' $B/n6.err"
  done; done
  # what stays allowed there is right: extensions, compares, moves, and the F16C intrinsics
  if $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; then
    n="badactor/6.1 F16C intrinsics and extensions of a half on a target without SSE2"
    if ! SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -w -fpass-plugin="$PLUGIN" -O2 -mf16c -DCASE=0 -c "$HERE/badactor6_nosse2.c" -o "$B/n6.o" 2> "$B/n6.err"; then bad "$n: build" "$(head -c 200 "$B/n6.err")"
    elif nm -u "$B/n6.o" | grep -q __gnu_h2f_ieee; then skip "$n" "compiled, not run: libgcc has no __gnu_h2f_ieee, which LLVM $LLVM_MAJOR calls"
    else check "$n" bash -c "ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 $B/n6.o $B/start32.o /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o $B/n6.x && timeout 60 $B/n6.x"; fi
  else skip "badactor/6.1 F16C intrinsics without SSE2" "no 32-bit C library"; fi
}
