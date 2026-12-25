# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group wide512: 512-bit integer operations and mask registers. Sourced by run-tests.sh.
run_wide512() {
  echo "== wide512: AVX-512 integer and mask-register operations below AVX-512"
  local FE="-mavx512f -mavx512bw -mavx512vl -mavx512dq -mavx512cd -Wall -Wno-unused-function"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local RUNGS=(
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|-mrm" "x86-64-O2|x86-64|-O2|-p4p" "ivb-O2|ivybridge|-O2|-ivb"
    "hsw-O2|haswell|-O2|-hsw" "pentium-m-m32|pentium-m|-O2 $M32|-p4"
  )
  group_equiv lanes "$HERE/wide512_lanes.c" "$FE" -skx "${RUNGS[@]}"
  group_equiv shift "$HERE/wide512_shift.c" "$FE" -skx "${RUNGS[@]}"
  group_equiv perm "$HERE/wide512_perm.c" "$FE" -skx "${RUNGS[@]}"
  group_equiv narrow "$HERE/wide512_narrow.c" "$FE" -skx "${RUNGS[@]}"
  group_equiv vbmi2 "$HERE/wide512_vbmi2.c" "$FE -mavx512vbmi2" -icl "${RUNGS[@]}"
  # on a CPU that has AVX-512, the oracle programs also run on the real hardware
  local t
  for t in lanes shift perm narrow; do
    if [ $HAVE_SDE = 1 ] && grep -qw avx512bw /proc/cpuinfo && grep -qw avx512cd /proc/cpuinfo; then
      check "equiv/$t: the real AVX-512 CPU agrees with the SDE oracle" \
        bash -c "./$t.oracle > $t.hw.out && cmp $t.oracle.out $t.hw.out"
    else skip "equiv/$t: real AVX-512 CPU" "no SDE, or a CPU without it"; fi
  done
  if [ $HAVE_SDE = 1 ] && grep -qw avx512_vbmi2 /proc/cpuinfo; then
    check "equiv/vbmi2: the real AVX512-VBMI2 CPU agrees with the SDE oracle" \
      bash -c "./vbmi2.oracle > vbmi2.hw.out && cmp vbmi2.oracle.out vbmi2.hw.out"
  else skip "equiv/vbmi2: real AVX512-VBMI2 CPU" "no SDE, or a CPU without it"; fi

  # constant time: the variable shuffles, compress and expand (ct_wide512.c)
  local B="$WORK/wide512ct" SF="-O2 -mavx512f -mavx512bw -mavx512vl -mavx512vbmi2 -w" cpu o tgt extra n=12
  mkdir -p "$B"
  $CLANG $SF -S -emit-llvm "$HERE/ct_wide512.c" -o "$B/sh.ll" || { bad "ct/wide512 front end"; return; }
  for cpu in core2 x86-64 ivybridge haswell; do
    for o in "swarog-lower,swarog-ct-check" "swarog-lower,default<O2>,swarog-ct-check"; do
      check "ct/wide512 $cpu ($o): $n functions, 0 violations" bash -c "SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin=$PLUGIN -passes='$o' $B/sh.ll -disable-output 2> $B/sh.$cpu.txt; [ \$(grep -c 'swarog_ct_probe_.*: ok (' $B/sh.$cpu.txt) = $n ] && ! grep -q VIOLATION $B/sh.$cpu.txt"
    done
  done
  for tgt in "core2:" "x86-64:" "haswell:" "pentium-m:-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"; do
    cpu=${tgt%%:*}; extra=${tgt#*:}
    if ! swarog_cc $cpu "" $SF $extra -c "$HERE/ct_wide512.c" -o "$B/sh.$cpu.o" 2> "$B/sh.$cpu.err"; then bad "ct/wide512 $cpu machine build" "$(head -c 200 "$B/sh.$cpu.err")"; continue; fi
    objdump -d --no-show-raw-insn -M intel "$B/sh.$cpu.o" > "$B/sh.$cpu.s"
    check "ct/wide512 $cpu machine code: $n functions, no conditional jump, no indexed memory operand" bash -c "[ \$(grep -c '^[0-9a-f]* <swarog_ct_probe_' $B/sh.$cpu.s) = $n ] && ! grep -v -w -E 'lea|nop[wl]?|jmp' $B/sh.$cpu.s | grep -E '\\sj[a-z]+\\s|\\[[a-z0-9]+\\+[a-z0-9]+\\*[1248]'"
  done
}
