#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# check-isa.sh <object-or-binary> <level>   level: ivb | x86-64 | pentium-m
# Disassembles with objdump and reports instructions outside the level.
# Prints the number of offending instructions (0 = clean) and the first few.
# Also prints an instruction-class histogram.
set -u
f=$1; level=$2
objdump -d --no-show-raw-insn -M intel "$f" 2>/dev/null | awk -F'\t' '/^ +[0-9a-f]+:/ {print $2}' > "${TMPDIR:-.}/isa.$$.txt"
total=$(wc -l < "${TMPDIR:-.}/isa.$$.txt")
# AVX2-only / FMA / BMI mnemonics (any operand size)
AVX2ONLY='^(vpbroadcast[bwdq]|vbroadcasti128|vperm(d|q|ps|pd|w)|vinserti128|vextracti128|vperm2i128|vpgather[dq][dq]|vgather[dq]p[sd]|vpmaskmov[dq]|vpsllv[dq]|vpsrlv[dq]|vpsrav[dq]|vpblendd|vfn?m(add|sub)[0-9]+[ps][sd]|vfm(addsub|subadd)[0-9]+p[sd]|andn|blsi|blsr|blsmsk|bextr|tzcnt|lzcnt|bzhi|pdep|pext|mulx|rorx|sarx|shlx|shrx|movbe)$'
# integer ymm operations (AVX2) except the AVX1 ones that use the vp prefix
AVX1VP='^(vptest|vpermilps|vpermilpd|vperm2f128|vpcmpestri|vpcmpistri)$'
case $level in
  ivb)
    bad=$(awk -v a="$AVX2ONLY" -v b="$AVX1VP" '{ m=$1; if (m ~ a) {print; next}
         if ($0 ~ /ymm/ && m ~ /^vp/ && m !~ b) print }' "${TMPDIR:-.}/isa.$$.txt") ;;
  x86-64|pentium-m)
    # SSE2 only: no VEX (v*) instructions, no SSE3/SSSE3/SSE4/POPCNT/CRC/F16C, no AVX2 stuff
    bad=$(awk '{ m=$1; if (m ~ /^v/ && m != "verr" && m != "verw") print;
         else if (m ~ /^(andn|bextr|pdep|pext|mulx|rorx|sarx|shlx|shrx|bzhi)$/ || m ~ /^(pshufb|phadd|phsub|pmaddubsw|psign|pmulhrsw|pabs|palignr|haddp|hsubp|lddqu|movddup|movshdup|movsldup|addsubp|pblend|blendv|pmovsx|pmovzx|pminu[dw]|pmaxu[dw]|pmins[b]|pmaxs[b]|pminsd|pmaxsd|pmulld|pmuldq|ptest|round|pextr[bdq]|pinsr[bdq]|insertps|extractps|dpp|mpsadbw|pcmpeqq|pcmpgtq|packusdw|popcnt|crc32|movbe|lzcnt|tzcnt)/) print }' "${TMPDIR:-.}/isa.$$.txt") ;;
  *) echo "unknown level $level"; exit 2 ;;
esac
n=$(printf '%s' "$bad" | grep -c .)
echo "instructions: $total, outside $level: $n"
[ "$n" -gt 0 ] && printf '%s\n' "$bad" | awk '{print $1}' | sort | uniq -c | sort -rn | head -8
echo "histogram (top):"; awk '{print $1}' "${TMPDIR:-.}/isa.$$.txt" | sort | uniq -c | sort -rn | head -${TOP:-8}
rm -f "${TMPDIR:-.}/isa.$$.txt"
[ "$n" -eq 0 ]
