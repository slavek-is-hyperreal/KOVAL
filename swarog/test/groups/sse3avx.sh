# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group sse3avx: the SSE3, SSSE3 and AVX operations a Pentium M, x86-64 or Core 2 lacks. Sourced by run-tests.sh.
run_sse3avx() {
  echo "== sse3avx"
  local NL="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  # the oracle runs on this machine's dpps: its NaN payloads are compared where they come in the usual order
  local DP=""
  if [ $HAVE_SDE = 1 ] && ! SDE=$SDE CLANG=$CLANG "$HERE/dpps-nan-order.sh" "$WORK"; then DP=-DDP_NO_PAYLOAD
    skip "sse3avx/dp_ps256 NaN payloads" "this processor returns the NaNs of vdpps in another order"; fi
  group_equiv ops "$HERE/sse3avx_equiv.c" "-mavx -Wall -Wno-unused-function $DP" -hsw \
    "pentium-m-m32|pentium-m|-O2 $NL|-p4" \
    "pentium-m-m32-nat|pentium-m|-O2 $NL|native" \
    "pentium-m-m32-O0|pentium-m|-O0 $NL|-p4" \
    "x86-64-O2|x86-64|-O2|-p4p" \
    "x86-64-O0|x86-64|-O0|-p4p" \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" \
    "core2-fast|core2|-O2 -ffast-math|-mrm" \
    "nehalem-O2|nehalem|-O2|-nhm" \
    "ivb-O2|ivybridge|-O2|-ivb" \
    "hsw-O2|haswell|-O2|-hsw" \
    "hsw-lowerall|haswell|-O2|-hsw" \
    "ivb-lowerall|ivybridge|-O2|native"

  # the rcp lines count differences from the 128-bit instruction and inaccurate results: both zero
  if [ -s ops.oracle.out ]; then
    check "sse3avx/rcp, rsqrt: equal to the 128-bit instruction and accurate" bash -c \
      "grep -qx 'rcp256 0000000000000000' ops.oracle.out && grep -qx 'rsqrt256 0000000000000000' ops.oracle.out"
  fi

  # the MMX-register intrinsics of LLVM 20 and later: clang no longer writes them, IR does
  if [ "$LLVM_MAJOR" -ge 20 ]; then
    local S="$HERE/sse3avx_mmx"
    if $CLANG -O2 -mssse3 -Wno-override-module "${S}.ll" "${S}_main.c" -o mmxir.oracle 2> mmxir.err && ./mmxir.oracle > mmxir.oracle.out; then
      local cpu
      for cpu in core2 x86-64; do # core2 keeps the instructions, x86-64 lowers them
        check "sse3avx/mmxir $cpu: lowered results equal the instructions" bash -c "
          SWAROG_TARGET_CPU=$cpu $CLANG -O2 -Wno-override-module -fpass-plugin=$PLUGIN -c ${S}.ll -o mmxir.$cpu.o &&
          $CLANG -O2 mmxir.$cpu.o ${S}_main.c -o mmxir.$cpu && ./mmxir.$cpu > mmxir.$cpu.out && cmp mmxir.oracle.out mmxir.$cpu.out"
      done
      check "sse3avx/mmxir x86-64: nothing outside the CPU" "$CHECKISA" mmxir.x86-64.o x86-64
    else bad "sse3avx/mmxir oracle" "$(head -c 300 mmxir.err)"; fi
  fi

  expect_error neg-sse3avx-monitor pentium-m "" "-O2 -msse3" "$HERE/neg_sse3avx.c" \
    "cannot lower llvm.x86.sse3.monitor in function .*normally privileged" \
    "cannot lower llvm.x86.sse3.mwait in function .*normally privileged"

  # the variable shuffles stay constant time
  local cpu o
  for cpu in x86-64 core2; do
    for o in O0 O2; do
      $CLANG -$o -mavx -mssse3 -S -emit-llvm "$HERE/sse3avx_ct.c" -o sse3avx_ct.ll
      check "sse3avx/ct $cpu -$o: after lowering and after -O2" bash -c "
        for p in swarog-lower 'swarog-lower,default<O2>,swarog-ct-check'; do
          SWAROG_LOWER_ALL=1 SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin=$PLUGIN -passes=\"\$p\" -swarog-ct-check sse3avx_ct.ll -disable-output 2> sse3avx_ct.txt || exit 1
          [ \$(grep -c 'swarog_ct_probe_.*: ok (' sse3avx_ct.txt) -ge 5 ] && ! grep VIOLATION sse3avx_ct.txt || exit 1
        done"
    done
    check "sse3avx/ct $cpu: no branch in the machine code of the probes" bash -c "
      SWAROG_TARGET_CPU=$cpu $CLANG -O2 -mavx -mssse3 -fpass-plugin=$PLUGIN -c $HERE/sse3avx_ct.c -o sse3avx_ct.o &&
      objdump -d sse3avx_ct.o | grep -q swarog_ct_probe && ! objdump -d sse3avx_ct.o | grep -E '\sj[a-z]+\s'"
  done
}
