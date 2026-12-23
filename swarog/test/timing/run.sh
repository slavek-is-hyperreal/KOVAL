#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# run.sh [samples] [repetitions]: statistical timing test (ct_timing.h) of the SM4 lowering on
# each way to compute the S-box. Not part of the test suite: timing needs a quiet machine.
# Env: PLUGIN, CLANG (see ../llvm-env.sh), CORE (the processor core to run on, default 1).
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/../llvm-env.sh"
llvm_env_check || exit 2
ulimit -c 0
W=$(mktemp -d) || exit 2
grep -m1 'model name' /proc/cpuinfo
rc=0
# "target CPU|extra flags|S-box"
for t in "x86-64||SSE2 (bit planes)" "core2||SSSE3 (pshufb)" "ivybridge||SSSE3 with AVX encoding"; do
  IFS='|' read -r cpu flags what <<< "$t"
  echo "== $what: lowered for $cpu $flags"
  SWAROG_TARGET_CPU=$cpu $CLANG -O2 -mavx -msm4 $flags -fpass-plugin="$PLUGIN" "$HERE/ct_timing_sm4.c" -o "$W/t" -lm || { rc=2; continue; }
  taskset -c "${CORE:-1}" "$W/t" "$@"; r=$?
  [ $r -gt $rc ] && rc=$r
done
rm -f "$W/t"; rmdir "$W"
exit $rc
