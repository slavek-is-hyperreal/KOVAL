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
    "hsw-O2|haswell|-O2|-hsw" "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O0 $M32|native"
    # AVX-NE-CONVERT without AVX512_BF16: bfloat is rewritten there too, vcvtneps2bf16 stays
    "srf-O2|sierraforest|-O2|-srf")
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
  # (Files named bf16_*: other groups run in the same folder at the same time, and one has a test `fast`.)
  for s in plain fast; do
    local XF=$PF; [ $s = fast ] && XF="$PF -ffast-math"
    if ! $CLANG -O2 $XF $W "$HERE/bf16_$s.c" -o "bf16_$s.oracle" 2> "bf16_$s.oracle.err" || ! "./bf16_$s.oracle" > "bf16_$s.oracle.out"; then
      bad "bf16/$s: native build" "$(head -c 200 "bf16_$s.oracle.err")"; continue
    fi
    for f in -O2 -O0; do
      [ $s = fast ] && [ $f = -O0 ] && continue
      for name in core2 x86-64 haswell pentium-m; do
        local n="bf16_$s$f.$name" M="" built=0
        # clang 18 knows __bf16 on i386 only with SSE2 asked for
        [ $name = pentium-m ] && M="$M32 -msse2"
        if swarog_cc $name "" $f $M $XF $W -c "$HERE/bf16_$s.c" -o "$n.o" 2> "$n.err"; then
          if [ -z "$M" ]; then $CLANG "$n.o" -o "$n.bin" 2>> "$n.err" && built=1
          else # as in group_equiv: our own _start and the 32-bit runtime libraries
            $CLANG -m32 -c "$HERE/start32.s" -o start32.o 2>> "$n.err" &&
              ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$n.o" start32.o /usr/lib32/libc.so.6 \
                 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$n.bin" 2>> "$n.err" && built=1
          fi
        fi
        [ $built = 1 ] || { bad "bf16/$s $f on $name: build" "$(head -c 200 "$n.err")"; continue; }
        new_symbols "bf16/$s $f on $name" "$n.o" "$HERE/bf16_$s.c" "-O2 $M $XF $W"
        if [ $name != haswell ]; then check "bf16/$s $f on $name prints what the native build prints" bash -c "./$n.bin | cmp - bf16_$s.oracle.out"
        elif [ $HAVE_SDE = 1 ]; then check "bf16/$s $f on $name prints what the native build prints" bash -c "'$SDE' -hsw -- ./$n.bin | cmp - bf16_$s.oracle.out"
        else skip "bf16/$s $f on $name" "SDE unset"; fi
      done
    done
  done
  # ordinary casts and sign operations keep denormals in code compiled for bf16 instructions, only the intrinsics give
  # zero; the program knows the right values (a native build is no oracle here: llvm-project#221052)
  local d
  for d in "core2|-O0|" "core2|-O2|" "haswell|-O2|-hsw" "core2|-O2 -ffp-model=strict|" "sierraforest|-O2|-srf"; do
    local cpu=${d%%|*} o=${d#*|} chip=${d##*|} X="$BF16_DP_F"; o=${o%|*}
    [ $cpu = sierraforest ] && X="$BF16_NE_F -DNATIVE_NE"
    name="bf16/denormals in casts and sign operations: $cpu $o"
    if ! swarog_cc $cpu "" $o $PF $X -w "$HERE/bf16_denormal.c" -o denormal.bin 2> denormal.err; then bad "$name" "$(head -c 200 denormal.err)"
    elif [ -z "$chip" ]; then check "$name" ./denormal.bin
    elif [ $HAVE_SDE = 1 ]; then check "$name" sde "$chip" ./denormal.bin
    else skip "$name" "SDE unset"; fi
  done
  if $CLANG -O2 $PF -w "$HERE/bf16_denormal.c" -c -o denormal.n.o 2> denormal.err && $CLANG denormal.n.o -o denormal.n && [ $HAVE_SDE = 1 ]; then
    check "bf16/denormals: a native build without bf16 instructions agrees with the program's values" sde -spr ./denormal.n
  fi
  # loops with inlined __bf16 helpers vectorize (no empty asm left behind)
  for name in core2 haswell; do
    check "bf16/loops with inlined __bf16 helpers vectorize on $name" bash -c "[ \$(SWAROG_TARGET_CPU=$name $HERE/bf16-loops.sh $CLANG -fpass-plugin=$PLUGIN) = 3 ]"
  done
  # without SSE2 every operation is refused (no MXCSR, no XMM registers)
  cat > "$WORK/neg_bf16.c" <<'EOS'
#define __MM_MALLOC_H
#include <immintrin.h>
__m128 f_dp(__m128 s, __m128bh a, __m128bh b) { return _mm_dpbf16_ps(s, a, b); }
__m128bh f_cvt(__m128 a) { return _mm_cvtneps_pbh(a); }
__m128 f_ne(const void *p) { return _mm_bcstnebf16_ps(p); }
EOS
  expect_error neg-bf16-i586 i586 "" "-mavx512bf16 -mavx512vl -mavxneconvert -O2 -m32 -ffreestanding -D__MM_MALLOC_H" "$WORK/neg_bf16.c" \
    "cannot lower llvm.x86.avx512bf16.dpbf16ps.128 in function f_dp.*needs SSE2" \
    "cannot lower ret in function f_cvt.*cannot return a bfloat from a function without SSE2" \
    "cannot lower llvm.x86.vbcstnebf162ps128 in function f_ne.*needs SSE2"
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
