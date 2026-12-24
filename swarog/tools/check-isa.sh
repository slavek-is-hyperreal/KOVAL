#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# check-isa.sh <object-or-binary> <level>   level: ivb | core2 | x86-64 | pentium-m
# Disassembles with objdump and reports instructions outside the level.
# Prints the number of offending instructions (0 = clean) and the first few.
# Also prints an instruction-class histogram.
# Exit status: 0 = clean, 1 = findings, 2 = not checked (usage, objdump failed, or no instruction
# read: a missing file, an object without code). Then the reason is on stderr and there is no verdict.
set -u
[ $# -ge 2 ] || { echo "usage: check-isa.sh <object-or-binary> ivb|core2|x86-64|pentium-m [--strict]" >&2; exit 2; }
f=$1; level=$2; strict=${3:-}
die() { echo "check-isa: $f: not checked: $1" >&2; exit 2; }
tmp=$(mktemp "${TMPDIR:-.}/isa.XXXXXX") || die "cannot create a temporary file"
trap 'rm -f "$tmp"' EXIT
(set -o pipefail
 objdump -d --no-show-raw-insn -M intel "$f" | awk -F'\t' '/^ +[0-9a-f]+:/ {print $2}' > "$tmp") || die "objdump failed"
total=$(wc -l < "$tmp")
[ "$total" -gt 0 ] || die "no instruction read"
# AVX2-only / FMA / BMI mnemonics (any operand size).
# tzcnt (F3 0F BC) is handled separately below: LLVM emits it as `rep bsf` for cttz
# (objdump prints tzcnt), which is correct on pre-BMI CPUs; the bytes cannot tell it from a
# hand-written tzcnt. Default: reported in a NOTE line; "--strict" (3rd argument): counted.
AVX2ONLY='^(vpbroadcast[bwdq]|vbroadcasti128|vperm(d|q|ps|pd|w)|vinserti128|vextracti128|vperm2i128|vpgather[dq][dq]|vgather[dq]p[sd]|vpmaskmov[dq]|vpsllv[dq]|vpsrlv[dq]|vpsrav[dq]|vpblendd|vfn?m(add|sub)[0-9]+[ps][sd]|vfm(addsub|subadd)[0-9]+p[sd]|andn|blsi|blsr|blsmsk|bextr|lzcnt|bzhi|pdep|pext|mulx|rorx|sarx|shlx|shrx|movbe)$'
# integer ymm operations (AVX2) except the AVX1 ones that use the vp prefix
AVX1VP='^(vptest|vpermilps|vpermilpd|vperm2f128|vpcmpestri|vpcmpistri)$'
case $level in
  ivb)
    bad=$(awk -v a="$AVX2ONLY" -v b="$AVX1VP" '{ m=$1; if (m ~ a) {print; next}
         if ($0 ~ /ymm/ && m ~ /^vp/ && m !~ b) print }' "$tmp") ;;
  core2)
    # SSSE3 allowed; nothing newer (no SSE4.x, POPCNT, AES, PCLMUL, AVX, BMI, MOVBE, LZCNT, CRC32).
    bad=$(awk '{ m=$1; if (m ~ /^v/ && m != "verr" && m != "verw") print;
         else if (m ~ /^(andn|bextr|pdep|pext|mulx|rorx|sarx|shlx|shrx|bzhi|blsi|blsr|blsmsk)$/ || m ~ /^(pblend|blendv|pmovsx|pmovzx|pminu[dw]|pmaxu[dw]|pmins[b]|pmaxs[b]|pminsd|pmaxsd|pmulld|pmuldq|ptest|round|pextr[bdq]|pinsr[bdq]|insertps|extractps|dpp|mpsadbw|pcmpeqq|pcmpgtq|packusdw|popcnt|crc32|movbe|lzcnt|aes|pclmul|phminposuw|pcmp[ei]str|movntdqa|cmpxchg16b|xbegin|xend|xtest|clflushopt|clwb|rdrand|rdseed|sha|rdtscp)/) print }' "$tmp") ;;
  x86-64|pentium-m)
    # SSE2 only: no VEX (v*) instructions, no SSE3/SSSE3/SSE4/POPCNT/CRC/F16C, no AVX2 stuff
    bad=$(awk '{ m=$1; if (m ~ /^v/ && m != "verr" && m != "verw") print;
         else if (m ~ /^(andn|bextr|pdep|pext|mulx|rorx|sarx|shlx|shrx|bzhi)$/ || m ~ /^(pshufb|phadd|phsub|pmaddubsw|psign|pmulhrsw|pabs|palignr|haddp|hsubp|lddqu|movddup|movshdup|movsldup|addsubp|pblend|blendv|pmovsx|pmovzx|pminu[dw]|pmaxu[dw]|pmins[b]|pmaxs[b]|pminsd|pmaxsd|pmulld|pmuldq|ptest|round|pextr[bdq]|pinsr[bdq]|insertps|extractps|dpp|mpsadbw|pcmpeqq|pcmpgtq|packusdw|popcnt|crc32|movbe|lzcnt|aes|pclmul|phminposuw|pcmp[ei]str|movntdqa|rdtscp)/) print }' "$tmp") ;;
  *) echo "check-isa: unknown level $level" >&2; exit 2 ;;
esac
ntz=$(awk '$1 == "tzcnt"' "$tmp" | grep -c .)
if [ "$strict" = "--strict" ]; then
  bad=$(printf '%s\n%s\n' "$bad" "$(awk '$1 == "tzcnt"' "$tmp")" | sed '/^$/d')
fi
n=$(printf '%s' "$bad" | grep -c .)
echo "instructions: $total, outside $level: $n"
[ "$n" -gt 0 ] && printf '%s\n' "$bad" | awk '{print $1}' | sort | uniq -c | sort -rn | head -8
[ "$ntz" -gt 0 ] && [ "$strict" != "--strict" ] && echo "NOTE: $ntz tzcnt-encoded (F3 0F BC) instructions: LLVM 'rep bsf' idiom or hand-written tzcnt; pass --strict as 3rd argument to count them"
echo "histogram (top):"; awk '{print $1}' "$tmp" | sort | uniq -c | sort -rn | head -${TOP:-8}
[ "$n" -eq 0 ]
