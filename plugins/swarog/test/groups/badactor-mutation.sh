# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group badactor: each takes one fix of a review finding back. Sourced by run-mutation.sh.
ba_cc() { # <mutation> <cpu> <features> <clang args>...
  local m=$1 cpu=$2 fe=$3; shift 3
  SWAROG_TARGET_CPU=$cpu SWAROG_TARGET_FEATURES=$fe $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-review-mutation=$m -w "$@"
}
ba_expect() { # <mutation> <text> <command that must succeed without it and fail with it>
  echo "== mutation $1: $2"
  if ! $3 0 > ba.log 2>&1; then echo "control FAILED: $(head -c 200 ba.log)"; fail=1
  elif $3 $1 > ba.log 2>&1; then echo "MUTATION NOT DETECTED ($1)"; fail=1
  else echo "detected ($1)"; fi
}
ba_vnni() { ba_cc $1 x86-64 +avx,+avx2,+avxvnni -O2 -mavx512vnni -mavx512vl -c "$HERE/badactor_vnni.c" -o ba.o; }
ba_unchecked=
ba_minus() { # check-isa: 1 is a finding, more is "not checked" and detects nothing
  ba_cc $1 haswell -avx2 -O2 -mavx2 -c "$HERE/badactor_minus.c" -o ba.o || return
  "$ROOT/tools/check-isa.sh" ba.o ivb; local rc=$?
  [ $rc -le 1 ] || ba_unchecked="check-isa exit $rc (mutation $1)"
  return $rc
}
ba_const() { ba_cc $1 core2 "" -O2 -mavx2 "$HERE/badactor_const.c" -o ba.x && "$SDE" -hsw -- ./ba.x > ba.x.txt && cmp ba.const.txt ba.x.txt; }
ba_fast() { ba_cc $1 core2 "" -O2 -ffast-math $BAFE "$HERE/badactor_fast.c" -o ba.x && "$SDE" -mrm -- ./ba.x > ba.x.txt && cmp ba.fast.txt ba.x.txt; }
# The hang itself is no proof: the backend did finish once in the CI (never in 99 runs elsewhere). The fix is visible in the
# IR: an empty asm hides the constant. That the compiler finishes with it is test badactor/1.4.
ba_loop() { ba_cc $1 core2 "" -O2 -mavx512f -mavx512vl -S -emit-llvm "$HERE/badactor_loop.c" -o ba.ll && grep -q 'call i32 asm ""' ba.ll; }
ba_minmax() { ba_cc $1 x86-64 "" -O2 -mavx "$HERE/badactor_minmax.c" -o ba.x && "$SDE" -ivb -- ./ba.x > ba.x.txt && cmp ba.mm.txt ba.x.txt; }
[ "$LLVM_MAJOR" -ge 19 ] || ba_expect 154 "constants stay visible to the backend of LLVM 18" ba_loop
ba_vararg() { ba_cc $1 core2 "" -O2 -mavx2 "$HERE/badactor_vararg.c" -o ba.x && ./ba.x > ba.x.txt; }
ba_expect 156 "wide variable arguments are not put in memory" ba_vararg
ba_expect 151 "no feature of the other alternative of a rule" ba_vnni
ba_expect 152 "a feature taken away from the target CPU is not written to the functions" ba_minus
ba_ir() { # <mutation> <cpu> <features> <passes> <input>
  SWAROG_TARGET_CPU=$2 SWAROG_TARGET_FEATURES=$3 $OPT -load-pass-plugin="$PLUGIN" -swarog-debug-review-mutation=$1 "-passes=$4" -S "$HERE/$5" -o ba.ll
}
ba_implied() { ba_ir $1 x86-64 +avx swarog-lower badactor_implied.ll && $LLC ba.ll -o ba.s; }
ba_undef() { ba_ir $1 nocona "" "swarog-lower,default<O2>" badactor_shuffle_undef.ll && [ "$(grep -c '^  ret ' ba.ll)" = 4 ] && ! grep '^  ret ' ba.ll | grep -E 'poison|undef'; }
ba_expect 157 "a feature that another one implies is lost" ba_implied
ba_expect 158 "the table of a run-time shuffle is not frozen" ba_undef
[ -z "$ba_unchecked" ] || { echo "control FAILED: $ba_unchecked"; fail=1; }
if [ -n "${SDE:-}" ]; then
  BAFE="-mavx512f -mavx512vl -mavx512dq"
  $CLANG -O2 -mavx2 "$HERE/badactor_const.c" -o ba.n && "$SDE" -hsw -- ./ba.n > ba.const.txt
  $CLANG -O2 -ffast-math $BAFE "$HERE/badactor_fast.c" -o ba.n && "$SDE" -skx -- ./ba.n > ba.fast.txt
  ba_expect 150 "the rounding constant is visible to the optimizer" ba_const
  $CLANG -O2 -mavx "$HERE/badactor_minmax.c" -o ba.n && "$SDE" -ivb -- ./ba.n > ba.mm.txt
  ba_expect 155 "256-bit min and max as compare and select" ba_minmax
  # LLVM 23 has no such function attributes
  [ "$LLVM_MAJOR" -ge 23 ] || ba_expect 153 "the fast-math attributes stay on a function with a lowered instruction" ba_fast
else echo "== mutations 150, 153 SKIPPED (no SDE)"; fi
