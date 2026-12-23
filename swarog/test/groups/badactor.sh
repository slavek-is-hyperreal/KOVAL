# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group badactor: findings of the adversarial reviews (docs/development.md). A test here fails until its
# finding is fixed. Mutations: badactor-mutation.sh. Sourced by run-tests.sh.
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
}
