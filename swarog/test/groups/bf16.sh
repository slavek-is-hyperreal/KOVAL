# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group bf16: AVX512_BF16 and AVX-NE-CONVERT. Sourced by run-tests.sh.
# Oracles: SDE -spr (AVX512_BF16), -lnl (AVX-NE-CONVERT).
BF16_DP_F="-mavx512f -mavx512bw -mavx512vl -mavx512bf16"
BF16_NE_F="-mavx2 -mavxneconvert"
run_bf16() {
  echo "== bf16"
  local W="-Wall -Wno-unused-function -Wno-unused-variable"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" "ivb-O2|ivybridge|-O2|-ivb"
    "hsw-O2|haswell|-O2|-hsw" "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O0 $M32|native")
  group_equiv dp "$HERE/bf16_dp.c" "$BF16_DP_F $W" -spr "${R[@]}"
  group_equiv cvt "$HERE/bf16_cvt.c" "$BF16_DP_F $W" -spr "${R[@]}"
  group_equiv ir "$HERE/bf16_ir.c" "$BF16_DP_F $W" -spr "${R[@]}"
  group_equiv ne "$HERE/bf16_ne.c" "$BF16_NE_F $W" -lnl "${R[@]}"
  # every half and bf16 value against the documented result, under DAZ too (see bf16_ne.c)
  local cpu
  for cpu in core2:-mrm ivybridge:-ivb haswell:-hsw; do
    local chip=${cpu#*:}; cpu=${cpu%:*}
    if ! swarog_cc $cpu "" -O2 $BF16_NE_F -DKAT "$HERE/bf16_ne.c" -o "kat.$cpu" 2> "kat.$cpu.err"; then
      bad "bf16/ne known answers $cpu build" "$(head -c 200 "kat.$cpu.err")"
    elif [ $HAVE_SDE = 1 ]; then
      check "bf16/ne on $cpu: every half and bf16 value as documented, in every MXCSR mode" sde "$chip" "./kat.$cpu"
    else skip "bf16/ne known answers $cpu" "SDE unset"; fi
  done
  # plain __bf16 code (and fast-math moves): the program built without SWARog is the oracle.
  # The oracle is always built with -O2: at -O0 LLVM 18 converts a returned __bf16 a second
  # time. No contraction: on haswell a * b - c in float would become a fused multiply-add.
  local s f name PF="-ffp-contract=off"
  for s in plain fast; do
    local XF=$PF; [ $s = fast ] && XF="$PF -ffast-math"
    if ! $CLANG -O2 $XF $W "$HERE/bf16_$s.c" -o "$s.oracle" 2> "$s.oracle.err" || ! "./$s.oracle" > "$s.oracle.out"; then
      bad "bf16/$s: native build" "$(head -c 200 "$s.oracle.err")"; continue
    fi
    for f in -O2 -O0; do
      [ $s = fast ] && [ $f = -O0 ] && continue
      for name in core2 x86-64 haswell; do
        local n="$s$f.$name"
        if ! swarog_cc $name "" $f $XF $W -c "$HERE/bf16_$s.c" -o "$n.o" 2> "$n.err" || ! $CLANG "$n.o" -o "$n.bin" 2>> "$n.err"; then
          bad "bf16/$s $f on $name: build" "$(head -c 200 "$n.err")"; continue
        fi
        new_symbols "bf16/$s $f on $name" "$n.o" "$HERE/bf16_$s.c" "-O2 $XF $W"
        if [ $name != haswell ]; then check "bf16/$s $f on $name prints what the native build prints" bash -c "./$n.bin | cmp - $s.oracle.out"
        elif [ $HAVE_SDE = 1 ]; then check "bf16/$s $f on $name prints what the native build prints" bash -c "'$SDE' -hsw -- ./$n.bin | cmp - $s.oracle.out"
        else skip "bf16/$s $f on $name" "SDE unset"; fi
      done
    done
  done
  # the oracle programs on the real processor, where it has the instructions
  local g t need flag
  for g in "dp:avx512_bf16 avx512vl" "cvt:avx512_bf16 avx512vl" "ir:avx512_bf16 avx512vl" "ne:avx_ne_convert"; do
    t=${g%%:*}; need=1
    for flag in ${g#*:}; do grep -q -w "$flag" /proc/cpuinfo || need=0; done
    [ $HAVE_SDE = 1 ] && [ -s "$t.oracle.out" ] || continue
    if [ $need = 1 ]; then check "bf16/$t: the real processor prints what the SDE oracle prints" bash -c "./$t.oracle | cmp - $t.oracle.out"
    else skip "bf16/$t on the real processor" "it lacks ${g#*:}"; fi
  done
}
