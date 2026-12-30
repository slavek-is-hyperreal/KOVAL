# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group fp16a: the base and the arithmetic of AVX512-FP16. Sourced by run-tests.sh.
# The oracle is Intel SDE Sapphire Rapids (no other machine here has AVX512-FP16).
FP16A_FE="-mavx512fp16 -mavx512vl -mavx512bw -mavx512dq -Wall -Wno-unused-function"
fp16a_rungs() {
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "hsw-O2|haswell|-O2|-hsw"
    "skx-O2|skylake-avx512|-O2|-skx" "pentium-m-m32|pentium-m|-O2 $M32|-p4"
    "x86-64-O0|x86-64|-O0|-p4p" "ivb-O2|ivybridge|-O2|-ivb")
}
# FP16A_ONLY="fma special": only these programs (a short job of the queue has 240 s). Each test is a
# line of its own that starts with group_equiv: the rule checker reads the oracle names from them.
fp16a_want() { [ -z "${FP16A_ONLY:-}" ] || [[ " $FP16A_ONLY " == *" $1 "* ]]; }
run_fp16a() {
  echo "== fp16a"
  local R; fp16a_rungs
  # the multiply in 16-bit lanes, the way of the trial that is not the default
  local INT="core2-mulint|core2|-O2 -fplugin=$PLUGIN -mllvm -swarog-fp16-mul=int|-mrm"
  if fp16a_want base; then
    group_equiv base "$HERE/fp16a_base.c" "$FP16A_FE" -spr "${R[@]}" "$INT"
  fi
  if fp16a_want arith; then
    group_equiv arith "$HERE/fp16a_arith.c" "$FP16A_FE" -spr "${R[@]}" "$INT"
  fi
  if fp16a_want fma; then
    group_equiv fma "$HERE/fp16a_fma.c" "$FP16A_FE" -spr "${R[@]}"
  fi
  if fp16a_want special; then
    group_equiv special "$HERE/fp16a_special.c" "$FP16A_FE" -spr "${R[@]}"
  fi
  if fp16a_want rcp; then
    group_equiv rcp "$HERE/fp16a_rcp.c" "$FP16A_FE" -spr "${R[@]}"
  fi
  if fp16a_want imm; then
    group_equiv imm "$HERE/fp16a_imm.c" "$FP16A_FE" -spr "${R[@]}"
  fi
  # constant operands: the compiler finishes, and the results are those of values read at run time
  if fp16a_want const; then
    group_equiv const "$HERE/fp16a_const.c" "$FP16A_FE" -spr "${R[@]}"
  fi
  # -ffast-math must not loosen the float steps of a lowered half operation. The oracle is built
  # without it: the native fast build divides through vrcpph, an estimate
  if fp16a_want fast; then
    ORACLE_FE="-fno-fast-math" group_equiv fast "$HERE/fp16a_fast.c" "-ffast-math $FP16A_FE" -spr \
      "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "pentium-m-m32|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|-p4"
      # (not on targets with F16C: there the backend does this arithmetic, with its own estimates)
  fi
  # special values through the fused forms: self-checking, needs no SDE
  if fp16a_want fmaspecial; then
    local sc so sn
    for sc in "core2 -O2" "core2 -O0" "ivybridge -O2"; do
      so=${sc#* } sn=fmaspecial.${sc// /}
      if swarog_cc ${sc% *} "" $so -mavx512fp16 -mavx512vl "$HERE/fp16a_fmaspecial.c" -o $sn 2> $sn.err; then
        check "fp16a/fmaspecial $sc: fused forms on special values" ./$sn
      else bad "fp16a/fmaspecial $sc build" "$(head -c 200 $sn.err)"; fi
    done
  fi
}
