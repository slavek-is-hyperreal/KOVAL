# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group bf16. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
#  190. the dot product adds the even pair first
#  191. the product rounded to float before the add (not fused)
#  192. the dot product rounds by the caller's MXCSR
#  193. the accumulator not read as zero when denormal
#  194. a NaN of the second source wins over one of the first
#  195. subnormal results of the dot product not flushed
#  196. float to bf16 rounds ties away from zero
#  197. float to bf16 does not quiet a NaN
#  198. even and odd elements swapped (NE-CONVERT)
#  199. a denormal half read as zero
#  200. bfloat values kept, not rewritten to half
#  201. fptrunc to bfloat left to become a conversion to half
#  202. fast-math flags and nofpclass kept on values that become half
# The control builds every program for core2 and compares it with the native instructions: on
# SDE, or without SDE on a processor that has AVX512_BF16 (NE-CONVERT needs SDE there).
# 200 to 202 compare with a native build and need neither.
declare -A BFF BFC
BFF[dp]="-mavx512f -mavx512bw -mavx512vl -mavx512bf16"; BFC[dp]=-spr
BFF[cvt]="${BFF[dp]}"; BFC[cvt]=-spr
BFF[ir]="${BFF[dp]}"; BFC[ir]=-spr
BFF[ne]="-mavx2 -mavxneconvert"; BFC[ne]=-lnl
bf_cpu_has() { local f; for f in "$@"; do grep -q -w "$f" /proc/cpuinfo || return 1; done; }
bf_tests=; bf_hsw=
if [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; then bf_tests="dp cvt ir ne"; bf_hsw=sde
else
  bf_cpu_has avx512_bf16 avx512vl avx512bw && bf_tests="dp cvt ir"
  bf_cpu_has avx2 fma f16c && bf_hsw=native
fi
bf_run() { # test program, cpu, extra clang options...; 0 when the output equals the oracle's
  local t=$1 cpu=$2; shift 2
  SWAROG_TARGET_CPU=$cpu $CLANG -O2 ${BFF[$t]} -c "$HERE/bf16_$t.c" -o "bf.$t.o" -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "$@" 2> bf.err || return 2
  $CLANG "bf.$t.o" -o "bf.$t.bin" || return 2
  if [ "$cpu" = haswell ] && [ "$bf_hsw" = sde ]; then "$SDE" -hsw -- "./bf.$t.bin" > "bf.$t.out"; else "./bf.$t.bin" > "bf.$t.out"; fi
  cmp -s "bf.$t.out" "bf.$t.oracle.out"
}
for t in $bf_tests; do
  if $CLANG -O2 ${BFF[$t]} "$HERE/bf16_$t.c" -o "bf.$t.oracle" &&
     { if [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; then "$SDE" ${BFC[$t]} -- "./bf.$t.oracle"; else "./bf.$t.oracle"; fi; } > "bf.$t.oracle.out" &&
     bf_run "$t" core2; then echo "control: bf16_$t on core2 equals the instructions (ok)"
  else echo "control FAILED (bf16_$t)"; fail=1; fi
done
if [ -n "$bf_tests" ] && [ -n "$bf_hsw" ]; then
  bf_run dp haswell && echo "control: bf16_dp on haswell (FMA) equals the instructions (ok)" || { echo "control FAILED (bf16_dp, haswell)"; fail=1; }
fi
bf_mut() { # number, test program, cpu, what, lines (regex of their names), how many of them must differ
  case " $bf_tests " in *" $2 "*) ;; *) echo "note: bf16 mutation $1 ($4, $3) skipped: no oracle for bf16_$2 here"; return ;; esac
  [ "$3" != haswell ] || [ -n "$bf_hsw" ] || { echo "note: bf16 mutation $1 ($4) skipped on haswell"; return; }
  bf_run "$2" "$3" -mllvm "-swarog-debug-bf16-mutation=$1"; local rc=$? n=0
  [ $rc = 1 ] && n=$(diff "bf.$2.oracle.out" "bf.$2.out" | grep -c -E "^> ($5) ")
  if [ "$n" = "$6" ]; then echo "detected ($1, $4): $n of $6 expected lines of bf16_$2 differ on $3"
  else echo "MUTATION NOT DETECTED ($1, $4): $n of $6 expected lines of bf16_$2 differ on $3, rc=$rc"; fail=1; fi
}
echo "== mutations 190-202: bf16"
BFDP="(mask_|maskz_)?dpbf16_(128|256|512)"
bf_mut 190 dp core2 "pair order" "$BFDP" 9
bf_mut 191 dp core2 "not fused, double" "$BFDP|dpbf16_named" 10
bf_mut 191 dp haswell "not fused, FMA" "$BFDP|dpbf16_named" 10
bf_mut 192 dp core2 "caller's rounding control" "$BFDP|dpbf16_named" 10
bf_mut 193 dp core2 "no DAZ on the accumulator" "$BFDP|dpbf16_named" 10
bf_mut 194 dp core2 "NaN priority" "$BFDP|dpbf16_named" 10
bf_mut 195 dp core2 "no FTZ" "$BFDP|dpbf16_named" 10
bf_mut 195 dp haswell "no FTZ, FMA" "$BFDP|dpbf16_named" 10
bf_mut 196 cvt core2 "ties away" "(mask_|maskz_)?cvtn(e2)?[a-z0-9_]+|cvtness_sbh" 19
bf_mut 197 cvt core2 "NaN not quieted" "(mask_|maskz_)?cvtn(e2)?[a-z0-9_]+|cvtness_sbh" 19
bf_mut 198 ne core2 "even and odd swapped" "cvtne(e|o)[a-z0-9_]+" 8
bf_mut 199 ne core2 "denormal half as zero" "(bcstnesh|cvtne[eo]ph)_[0-9]+" 6
# without the rewrite the backend keeps bfloat as float: a library call per element
if SWAROG_TARGET_CPU=core2 $CLANG -O2 -mavx512f -mavx512bw -mavx512vl -mavx512bf16 -c "$HERE/bf16_ir.c" -o bf.ir200.o -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-bf16-mutation=200 2> bf.err &&
   nm -u bf.ir200.o | grep -q __truncsfbf2; then echo "detected (200, bfloat not rewritten): bf16_ir calls __truncsfbf2"
else echo "MUTATION NOT DETECTED (200, bfloat not rewritten): no __truncsfbf2 in bf16_ir"; fail=1; fi
bf_plain() { # number, program, extra flags, what
  local f="-O2 -ffp-contract=off $3"
  if $CLANG $f "$HERE/bf16_$2.c" -o "bf.$2.oracle" && "./bf.$2.oracle" > "bf.$2.oracle.out" &&
     SWAROG_TARGET_CPU=core2 $CLANG $f -c "$HERE/bf16_$2.c" -o "bf.$2.o" -fpass-plugin="$PLUGIN" 2> bf.err &&
     $CLANG "bf.$2.o" -o "bf.$2.bin" && "./bf.$2.bin" > "bf.$2.out" && cmp -s "bf.$2.out" "bf.$2.oracle.out"; then
    echo "control: bf16_$2 on core2 equals the native build (ok)"
  else echo "control FAILED (bf16_$2)"; fail=1; return; fi
  if SWAROG_TARGET_CPU=core2 $CLANG $f -c "$HERE/bf16_$2.c" -o "bf.m$1.o" -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm "-swarog-debug-bf16-mutation=$1" 2> bf.err &&
     $CLANG "bf.m$1.o" -o "bf.m$1.bin" && { "./bf.m$1.bin" > "bf.m$1.out"; ! cmp -s "bf.m$1.out" "bf.$2.oracle.out"; }; then
    echo "detected ($1, $4): bf16_$2 differs from the native build"
  else echo "MUTATION NOT DETECTED ($1, $4)"; fail=1; fi
}
bf_plain 201 plain "" "fptrunc becomes half"
# 202 is checked in the IR: whether the optimizer uses a kept promise depends on the major
# (LLVM 19 and 23 do in bf16_fast, LLVM 18 does not). LLVM 16 has no nofpclass.
bf_promises() { # extra clang options...; the promises that remain on half values
  SWAROG_TARGET_CPU=core2 $CLANG -O2 -ffast-math -S -emit-llvm "$HERE/bf16_fast.c" -o bf.fast.ll -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "$@" 2> bf.err || { echo build; return; }
  grep -c -E 'half [^,()]*nofpclass\(|nofpclass\([a-z ]*\) half' bf.fast.ll
}
if [ "$LLVM_MAJOR" -ge 17 ]; then
  n0=$(bf_promises); n1=$(bf_promises -mllvm -swarog-debug-bf16-mutation=202)
  if [ "$n0" = 0 ] && [ "${n1:-0}" != build ] && [ "${n1:-0}" -gt 0 ]; then echo "detected (202, fast-math promises kept): $n1 lines with nofpclass on half, 0 without the mutation"
  else echo "MUTATION NOT DETECTED (202, fast-math promises kept): $n0 lines without, $n1 with"; fail=1; fi
fi
