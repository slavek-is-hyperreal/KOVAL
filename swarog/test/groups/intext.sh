# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group intext: dot products, IFMA, VBMI, GFNI and other integer extensions. Sourced by run-tests.sh.
# Oracles: SDE -icl (VNNI, IFMA, GFNI, VBMI, BITALG), -tgl (VP2INTERSECT),
# -lnl (AVX-VNNI-INT8/16, SHA-512, SM3, SM4), -dmr (AVX10.2).
run_intext() {
  echo "== intext"
  local W="-Wall -Wno-unused-function -Wno-unused-variable"
  local AVX="-mavx512f -mavx512bw -mavx512vl"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|native"
    "ivb-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-nat|pentium-m|-O0 $M32|native")
  group_equiv vnni "$HERE/intext_vnni.c" "$AVX -mavx512vnni $W" -icl "${R[@]}"
  group_equiv ifma "$HERE/intext_ifma.c" "$AVX -mavx512ifma $W" -icl "${R[@]}"
  group_equiv gfni "$HERE/intext_gfni.c" "$AVX -mgfni $W" -icl "${R[@]}" \
    "wsm-lowerall|westmere|-O2|-wsm"
  group_equiv vbmi "$HERE/intext_vbmi.c" "$AVX -mavx512vbmi -mavx512bitalg $W" -icl "${R[@]}"
  group_equiv vp2 "$HERE/intext_vp2.c" "$AVX -mavx512vp2intersect $W" -tgl "${R[@]}"
  group_equiv int8 "$HERE/intext_int8.c" "-mavx2 -mavxvnniint8 $W" -lnl "${R[@]}"
  if [ "$LLVM_MAJOR" -ge 17 ]; then
    group_equiv hash "$HERE/intext_hash.c" "-mavx2 -msha512 -msm3 -msm4 $W" -lnl "${R[@]}"
    group_equiv int16 "$HERE/intext_int16.c" "-mavx2 -mavxvnniint16 $W" -lnl "${R[@]}"
  fi
  if [ "$LLVM_MAJOR" -ge 20 ]; then
    local ten=-mavx10.2; [ "$LLVM_MAJOR" -lt 22 ] && ten=-mavx10.2-512
    ten="$ten -msm4"
    group_equiv avx10 "$HERE/intext_avx10.c" "$ten $W" -dmr "${R[@]}"
  fi
  # the oracle programs on the real processor, where it has the instructions: SDE agrees with
  # hardware, so the lowered rungs (compared with SDE above) do too
  local g need flag
  for g in "vnni:avx512_vnni" "ifma:avx512ifma" "gfni:gfni" "vbmi:avx512vbmi avx512_bitalg" "vp2:avx512_vp2intersect" \
           "int8:avx_vnni_int8" "int16:avx_vnni_int16" "hash:sha512 sm3 sm4"; do
    t=${g%%:*}; need=1
    for flag in ${g#*:}; do grep -q -w "$flag" /proc/cpuinfo || need=0; done
    [ $HAVE_SDE = 1 ] && [ -s "$t.oracle.out" ] || continue
    if [ $need = 1 ]; then check "intext/$t: the real processor prints what the SDE oracle prints" bash -c "prlimit --core=0 ./$t.oracle | cmp - $t.oracle.out"
    else skip "intext/$t on the real processor" "it lacks ${g#*:}"; fi
  done
  if [ $HAVE_SDE = 1 ]; then
    local f bad=0 n=0
    for f in gfni.*.out gfni.oracle.out; do
      case $f in gfni.*.oracle.out) continue ;; esac
      [ -s "$f" ] || continue
      n=$((n+1))
      for t in kat_fips197_mul kat_aes_sbox; do grep -q "^$t 0000000000000001\$" "$f" || bad=$((bad+1)); done
    done
    [ $bad = 0 ] && [ $n -gt 0 ] && ok_ "intext/known answers (FIPS-197 product, AES S-box) in $n outputs" || bad "intext/known answers" "$bad wrong of $n"
    if [ "$LLVM_MAJOR" -ge 17 ]; then
      bad=0; n=0
      for f in hash.*.out hash.oracle.out; do
        case $f in hash.*.oracle.out) continue ;; esac
        [ -s "$f" ] || continue
        n=$((n+1))
        for t in kat_sm4_gbt32907 kat_sm4_two_lanes; do grep -q "^$t 0000000000000001\$" "$f" || bad=$((bad+1)); done
      done
      [ $bad = 0 ] && [ $n -gt 0 ] && ok_ "intext/known answers (SM4 example of GB/T 32907) in $n outputs" || bad "intext/SM4 known answer" "$bad wrong of $n"
    fi
  fi
}

# Constant time of the GFNI and IFMA lowerings (intext_ct.c); part of group ct.
ct_intext() {
  local B="$WORK/ct"; mkdir -p "$B"
  local F="-mavx512f -mavx512bw -mavx512vl -mavx512ifma -mgfni" N=15
  [ "$LLVM_MAJOR" -ge 17 ] && F="$F -msha512 -msm3 -msm4 -DCT_HASH" N=24
  $CLANG -O2 $F -S -emit-llvm "$HERE/intext_ct.c" -o "$B/ix.ll" || { bad "ct/intext frontend"; return; }
  local cpu o
  for cpu in core2 x86-64 ivybridge haswell westmere; do
    for o in "swarog-lower,swarog-ct-check" "swarog-lower,default<O2>,swarog-ct-check"; do
      check "ct/intext $cpu ($o): $N probes, secret data, 0 violations" bash -c "SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin=$PLUGIN -passes='$o' $B/ix.ll -disable-output 2> $B/ix.$cpu.txt; [ \$(grep -c 'swarog_ct_probe_.*: ok (.* [1-9][0-9]* secret-derived' $B/ix.$cpu.txt) = $N ] && ! grep -q VIOLATION $B/ix.$cpu.txt"
    done
  done
  local leaked="probe_lo128 probe_mul128"
  [ "$LLVM_MAJOR" -ge 17 ] && leaked="$leaked probe_sm4rnds"
  check "ct/intext control: a data-chosen element read in IFMA, GFNI and SM4 is rejected" bash -c "! SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin=$PLUGIN -passes='swarog-lower,swarog-ct-check' -swarog-debug-intext-mutation=129 $B/ix.ll -disable-output 2> $B/ixneg.txt; for p in $leaked; do grep -q \"\$p[0-9]*: VIOLATION vector element selected by a secret index\" $B/ixneg.txt || exit 1; done"
  local tgt extra
    for tgt in "core2:" "x86-64:" "ivybridge:" "haswell:" "pentium-m:-m32 -ffreestanding -fno-pic"; do
      cpu=${tgt%%:*}; extra=${tgt#*:}
      local n="$B/ix.$cpu"
      if ! swarog_cc $cpu "" -O2 $F $extra -c "$HERE/intext_ct.c" -o "$n.o" 2> "$n.err"; then bad "ct/intext $cpu machine build" "$(head -c 200 "$n.err")"; continue; fi
      objdump -d --no-show-raw-insn -M intel "$n.o" > "$n.s"
      # memory only at constant addresses (rip-relative, absolute, or through the register that
      # holds the 32-bit PIC base) and relative to the stack or the frame; a pointer register
      # could hold a secret-dependent address
      check "ct/intext $cpu machine code: $N probes, no conditional jump, no data-dependent address" bash -c "[ \$(grep -c '^[0-9a-f]* <swarog_ct_probe_' $n.s) = $N ] && ! grep -v -w -E 'lea|nop[wl]?|jmp' $n.s | grep -E '\\sj[a-z]+\\s|\\[' | grep -v -E '\\sj[a-z]+\\s' | grep -v -E '\\[(rip|rsp|rbp|esp|ebp)([+-]0x[0-9a-f]+)?\\]' | grep . && ! grep -v -w -E 'lea|nop[wl]?|jmp' $n.s | grep -E '\\sj[a-z]+\\s'"
    done
}
