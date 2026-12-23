# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group wide512. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
if [ -n "${SDE:-}" ]; then
  W5FE="-mavx512f -mavx512bw -mavx512vl -mavx512dq -mavx512cd -w"
  # oracle of each program on SDE Skylake-X, and the IR the mutants lower for core2
  for t in lanes shift perm narrow; do
    $CLANG -O2 $W5FE "$HERE/wide512_$t.c" -o w5$t.oracle &&
    "$SDE" -skx -- ./w5$t.oracle > w5$t.oracle.out 2>/dev/null
    $CLANG -O2 $W5FE -S -emit-llvm "$HERE/wide512_$t.c" -o w5$t.ll
  done
  $CLANG -O2 $W5FE -mavx512vbmi2 "$HERE/wide512_vbmi2.c" -o w5vbmi2.oracle &&
  "$SDE" -icl -- ./w5vbmi2.oracle > w5vbmi2.oracle.out 2>/dev/null
  $CLANG -O2 $W5FE -mavx512vbmi2 -S -emit-llvm "$HERE/wide512_vbmi2.c" -o w5vbmi2.ll
  W5CPU=core2 # the lowering target; haswell binaries run under SDE
  mutate_w5() { # <test program> <mutation number; 0 none>
    local run=""; [ $W5CPU = haswell ] && run="$SDE -hsw --"
    SWAROG_TARGET_CPU=$W5CPU $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-debug-wide512-mutation=$2 w5$1.ll -o w5$1.bc 2> w5.err &&
    $CLANG -O2 -march=$W5CPU w5$1.bc -o w5$1.bin 2>> w5.err || return 2
    { $run ./w5$1.bin > w5$1.out; } 2>/dev/null # a mutant store may fault
    DIFFS=$(diff w5$1.oracle.out w5$1.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s w5$1.oracle.out ] && cmp -s w5$1.oracle.out w5$1.out
  }
  for t in lanes shift perm narrow vbmi2; do
    if mutate_w5 $t 0; then echo "wide512 $t control: core2 lowering equals the oracle (ok)"; else echo "wide512 $t control FAILED: $DIFFS"; fail=1; fi
  done
  # every differing test must be one of those the mutation can reach
  expect_w5() { # <number> <mutation> <program> <regex of the tests> <text>
    echo "== mutation $1: $5"
    if mutate_w5 $3 $2; then echo "MUTATION NOT DETECTED"; fail=1
    elif [ -n "$DIFFS" ] && ! printf '%s\n' $DIFFS | grep -qvE "$4"; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  }
  expect_w5 110 1 perm '^(perm|expand)' "variable shuffles take the neighbouring 128-bit piece of the table"
  expect_w5 111 2 perm '^perm(2|ilpd)' "vpermi2var ignores the second-table bit; vpermilpd takes index bit 0"
  expect_w5 112 3 shift '^s(llv|rlv|rav)_' "variable shift counts are reduced modulo the width"
  expect_w5 113 4 lanes '^(pack|pmadd|pmulh|psadbw)' "native 128-bit pieces are joined in reverse order"
  expect_w5 113 4 shift '^s(ll|rl|ra)_[wdq](128|256|512)$' "the same for the shifts by an xmm count"
  expect_w5 114 5 narrow '^[rzum]_cvtus' "vpmovus reads its source as signed"
  expect_w5 115 6 narrow '^m_' "narrowing stores ignore the mask"
  expect_w5 116 7 perm '^compress' "compress leaves stale copies selected"
  expect_w5 117 8 lanes '^dbsad' "dbpsadbw uses wrong offsets in the shuffled operand"
  expect_w5 118 9 lanes '^(ktestc|kadd)' "ktestc inverts the wrong operand; kadd drops the carry"
  expect_w5 119 10 lanes '^conflict' "conflict detection misses the largest distance"
  expect_w5 140 7 vbmi2 '^compress' "compress of bytes and words leaves stale copies selected"
  expect_w5 141 11 vbmi2 '^(compress|expand)' "the count of mask bits below an element misses the farthest ones"
  # the other table and shift algorithms: compare/AND/OR (x86-64), vpermd and widening (haswell)
  for W5CPU in x86-64 haswell; do
    for t in shift perm; do
      if mutate_w5 $t 0; then echo "wide512 $t control: $W5CPU lowering equals the oracle (ok)"; else echo "wide512 $t control FAILED ($W5CPU): $DIFFS"; fail=1; fi
    done
    expect_w5 110 1 perm '^(perm|expand)' "table pieces exchanged, $W5CPU"
    expect_w5 112 3 shift '^s(llv|rlv|rav)_' "variable shift counts reduced modulo the width, $W5CPU"
  done
  W5CPU=core2
else echo "== mutations 110-119, 140, 141 SKIPPED (no SDE: Skylake-X oracle needs it)"; fi
