# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group bf16. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
#  150. the dot product adds the even pair first
#  151. the product rounded to float before the add (not fused)
#  152. the dot product rounds by the caller's MXCSR
#  153. the accumulator not read as zero when denormal
#  154. a NaN of the second source wins over one of the first
#  155. subnormal results of the dot product not flushed
#  156. float to bf16 rounds ties away from zero
#  157. float to bf16 does not quiet a NaN
#  158. even and odd elements swapped (NE-CONVERT)
#  159. a denormal half read as zero
#  160. bfloat values kept, not rewritten to half
#  161. fptrunc to bfloat left to become a conversion to half
# The control builds every program for core2 and compares it with the native instructions on SDE.
if [ -z "${SDE:-}" ] || [ ! -x "${SDE:-}" ]; then
  echo "== mutations 150-161: SKIPPED (SDE unset)"
else
declare -A BFF BFC
BFF[dp]="-mavx512f -mavx512bw -mavx512vl -mavx512bf16"; BFC[dp]=-spr
BFF[cvt]="${BFF[dp]}"; BFC[cvt]=-spr
BFF[ir]="${BFF[dp]}"; BFC[ir]=-spr
BFF[ne]="-mavx2 -mavxneconvert"; BFC[ne]=-lnl
bf_run() { # test program, cpu, extra clang options...; 0 when the output equals the oracle's
  local t=$1 cpu=$2; shift 2
  SWAROG_TARGET_CPU=$cpu $CLANG -O2 ${BFF[$t]} -c "$HERE/bf16_$t.c" -o "bf.$t.o" -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "$@" 2> bf.err || return 2
  $CLANG "bf.$t.o" -o "bf.$t.bin" || return 2
  if [ "$cpu" = haswell ]; then "$SDE" -hsw -- "./bf.$t.bin" > "bf.$t.out"; else "./bf.$t.bin" > "bf.$t.out"; fi
  cmp -s "bf.$t.out" "bf.$t.oracle.out"
}
for t in dp cvt ir ne; do
  $CLANG -O2 ${BFF[$t]} "$HERE/bf16_$t.c" -o "bf.$t.oracle" && "$SDE" ${BFC[$t]} -- "./bf.$t.oracle" > "bf.$t.oracle.out" &&
    bf_run "$t" core2 && echo "control: bf16_$t on core2 equals the instructions (ok)" || { echo "control FAILED (bf16_$t)"; fail=1; }
done
bf_run dp haswell && echo "control: bf16_dp on haswell (FMA) equals the instructions (ok)" || { echo "control FAILED (bf16_dp, haswell)"; fail=1; }
bf_mut() { # number, test program, cpu, what, lines (regex of their names), how many of them must differ
  bf_run "$2" "$3" -mllvm "-swarog-debug-bf16-mutation=$1"; local rc=$? n=0
  [ $rc = 1 ] && n=$(diff "bf.$2.oracle.out" "bf.$2.out" | grep -c -E "^> ($5) ")
  if [ "$n" = "$6" ]; then echo "detected ($1, $4): $n of $6 expected lines of bf16_$2 differ on $3"
  else echo "MUTATION NOT DETECTED ($1, $4): $n of $6 expected lines of bf16_$2 differ on $3, rc=$rc"; fail=1; fi
}
echo "== mutations 150-161: bf16"
BFDP="(mask_|maskz_)?dpbf16_(128|256|512)"
bf_mut 150 dp core2 "pair order" "$BFDP" 9
bf_mut 151 dp core2 "not fused, double" "$BFDP|dpbf16_named" 10
bf_mut 151 dp haswell "not fused, FMA" "$BFDP|dpbf16_named" 10
bf_mut 152 dp core2 "caller's rounding control" "$BFDP|dpbf16_named" 10
bf_mut 153 dp core2 "no DAZ on the accumulator" "$BFDP|dpbf16_named" 10
bf_mut 154 dp core2 "NaN priority" "$BFDP|dpbf16_named" 10
bf_mut 155 dp core2 "no FTZ" "$BFDP|dpbf16_named" 10
bf_mut 155 dp haswell "no FTZ, FMA" "$BFDP|dpbf16_named" 10
bf_mut 156 cvt core2 "ties away" "(mask_|maskz_)?cvtn(e2)?[a-z0-9_]+|cvtness_sbh" 19
bf_mut 157 cvt core2 "NaN not quieted" "(mask_|maskz_)?cvtn(e2)?[a-z0-9_]+|cvtness_sbh" 19
bf_mut 158 ne core2 "even and odd swapped" "cvtne(e|o)[a-z0-9_]+" 8
bf_mut 159 ne core2 "denormal half as zero" "(bcstnesh|cvtne[eo]ph)_[0-9]+" 6
# without the rewrite the backend keeps bfloat as float: a library call per element
if SWAROG_TARGET_CPU=core2 $CLANG -O2 ${BFF[ir]} -c "$HERE/bf16_ir.c" -o bf.ir160.o -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-bf16-mutation=160 2> bf.err &&
   nm -u bf.ir160.o | grep -q __truncsfbf2; then echo "detected (160, bfloat not rewritten): bf16_ir calls __truncsfbf2"
else echo "MUTATION NOT DETECTED (160, bfloat not rewritten): no __truncsfbf2 in bf16_ir"; fail=1; fi
if $CLANG -O2 -ffp-contract=off "$HERE/bf16_plain.c" -o bf.plain.oracle && ./bf.plain.oracle > bf.plain.oracle.out &&
   SWAROG_TARGET_CPU=core2 $CLANG -O2 -ffp-contract=off -c "$HERE/bf16_plain.c" -o bf.p161.o -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-bf16-mutation=161 2> bf.err &&
   $CLANG bf.p161.o -o bf.p161.bin; then
  if ./bf.p161.bin > bf.p161.out && diff bf.plain.oracle.out bf.p161.out | grep -q "^> bf16_conv "; then echo "detected (161, fptrunc becomes half): bf16_conv differs"
  elif ! cmp -s bf.p161.out bf.plain.oracle.out; then echo "detected (161, fptrunc becomes half): bf16_plain differs"
  else echo "MUTATION NOT DETECTED (161, fptrunc becomes half)"; fail=1; fi
else echo "control FAILED (161 build)"; fail=1; fi
fi
