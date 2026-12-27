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
#  203. values cross the calling convention without the empty asm: the optimizer sees a half
#  204. bfloat kept on a target with AVX-NE-CONVERT: the backend of LLVM has no blend for it
#  205. overloaded intrinsics keep their bfloat form
#  206. vector operands of inline asm as vectors of half
#  207. functions whose calls are all in the module keep half in their signature
#  208. MemorySanitizer checks the empty asm between half and i16
#  209. x86 instructions on bfloat taken for unknown operations
#  210. asm outputs that come as a struct become vectors of half
#  390. an ordinary cast to bfloat gives zero for a denormal, as the instruction does
# The control builds every program for core2 and compares it with the native instructions: on
# SDE, or without SDE on a processor that has AVX512_BF16 (NE-CONVERT needs SDE there).
# 200 to 206 compare with a native build, or look at the IR or the build, and need neither.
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
echo "== mutations 190-210: bf16"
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
# 202 is checked in the IR: whether the optimizer uses a kept promise depends on the major
# (LLVM 19 and 23 do in bf16_fast, LLVM 18 does not). LLVM 16 has no nofpclass.
bf_promises() { # extra clang options...; the promises that remain on half values
  SWAROG_TARGET_CPU=core2 $CLANG -O2 -ffast-math -DLINK= -S -emit-llvm "$HERE/bf16_fast.c" -o bf.fast.ll -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "$@" 2> bf.err || { echo build; return; }
  grep -c -E 'half [^,()]*nofpclass\(|nofpclass\([a-z ]*\) half' bf.fast.ll
}
if [ "$LLVM_MAJOR" -ge 17 ]; then
  n0=$(bf_promises); n1=$(bf_promises -mllvm -swarog-debug-bf16-mutation=202)
  if [ "$n0" = 0 ] && [ "${n1:-0}" != build ] && [ "${n1:-0}" -gt 0 ]; then echo "detected (202, fast-math promises kept): $n1 lines with nofpclass on half, 0 without the mutation"
  else echo "MUTATION NOT DETECTED (202, fast-math promises kept): $n0 lines without, $n1 with"; fail=1; fi
fi
# the programs of the second adversarial review
bf_sw() { local cpu=$1; shift; SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -w "$@"; }
bf_sees_half() { # extra options; uses of a half as a value in the IR of the sign tests
  bf_sw core2 -O2 -Dstatic= -S -emit-llvm "$HERE/badactor2_sign.c" -o bf.sign.ll "$@" 2> bf.err || { echo build; return; }
  grep -c -E 'fabs\.(v[0-9]+)?f16|fneg [a-z ]*half|fpext half|fpext <[0-9]+ x half>' bf.sign.ll
}
n0=$(bf_sees_half); n1=$(bf_sees_half -mllvm -swarog-debug-bf16-mutation=203)
if [ "$n0" = 0 ] && [ "${n1:-0}" != build ] && [ "${n1:-0}" -gt 0 ]; then echo "detected (203, no asm between half and i16): $n1 float operations on half, 0 without the mutation"
else echo "MUTATION NOT DETECTED (203, no asm between half and i16): $n0 without, $n1 with"; fail=1; fi
bf_build() { # number, what, cpu, options and sources...; the build passes without the mutation and fails with it
  local n=$1 what=$2 cpu=$3; shift 3
  if ! bf_sw $cpu "$@" -o bf.b.o 2> bf.err; then echo "control FAILED ($n build)"; fail=1; return; fi
  if bf_sw $cpu "$@" -o bf.b.o -mllvm "-swarog-debug-bf16-mutation=$n" 2> bf.err; then echo "MUTATION NOT DETECTED ($n, $what)"; fail=1
  else echo "detected ($n, $what): the build fails"; fi
}
bf_build 201 "fptrunc to bfloat not expanded" core2 -O2 -ffp-contract=off -c "$HERE/bf16_plain.c"
bf_build 204 "bfloat kept with AVX-NE-CONVERT" sierraforest -O2 -mavx512f -mavx512bw -mavx512vl -mavx512bf16 -c "$HERE/badactor2_nemask.c"
if $CLANG -O2 -march=skylake-avx512 -mavx512bf16 -emit-llvm -c "$HERE/badactor2_masked.c" -o bf.masked.bc 2> bf.err; then
  bf_build 205 "intrinsics not remapped" core2 -O2 -c bf.masked.bc
else echo "control FAILED (205 bitcode)"; fail=1; fi
bf_build 206 "asm operands as half" core2 -O2 -mavx512bf16 -mavx512vl -c "$HERE/badactor2_asm.c"
n0=$(SWAROG_TARGET_CPU=core2 "$HERE/bf16-loops.sh" $CLANG -fpass-plugin="$PLUGIN")
n1=$(SWAROG_TARGET_CPU=core2 "$HERE/bf16-loops.sh" $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-bf16-mutation=207)
if [ "$n0" = 3 ] && [ "$n1" -lt 3 ]; then echo "detected (207, half kept in local functions): $n1 of 3 loops vectorize"
else echo "MUTATION NOT DETECTED (207, half kept in local functions): $n0 loops without, $n1 with"; fail=1; fi
if $CLANG -O0 -w -fsanitize=memory "$HERE/badactor3_msan.c" -o bf.msan.n 2> /dev/null && ./bf.msan.n 2> /dev/null; then
  if bf_sw core2 -O0 -fsanitize=memory "$HERE/badactor3_msan.c" -o bf.msan 2> bf.err && ./bf.msan 2> /dev/null &&
     bf_sw core2 -O0 -fsanitize=memory "$HERE/badactor3_msan.c" -o bf.msan.m -mllvm -swarog-debug-bf16-mutation=208 2> bf.err && ! ./bf.msan.m 2> /dev/null; then
    echo "detected (208, asm checked by MemorySanitizer): a report"
  else echo "MUTATION NOT DETECTED (208, asm checked by MemorySanitizer)"; fail=1; fi
else echo "note: bf16 mutation 208 skipped: no MemorySanitizer runtime"; fi
bf_build 209 "native x86 instruction refused" sierraforest -O2 -mavx2 -mavxneconvert -c "$HERE/badactor3_ne.c"
bf_build 210 "asm struct result as half" core2 -O2 -mavx512bf16 -mavx512vl -DCASE=1 -c "$HERE/badactor3_asm.c"
bf_denormal() { bf_sw core2 -O2 -ffp-contract=off ${BFF[dp]} "$HERE/bf16_denormal.c" -o bf.den "$@" 2> bf.err || return 2; ./bf.den > bf.den.out; }
if ! bf_denormal; then echo "control FAILED (bf16_denormal)"; fail=1
else
  bf_denormal -mllvm -swarog-debug-bf16-mutation=390; rc=$?
  if [ $rc = 1 ] && grep -q '^bf16_denormal: [1-9]' bf.den.out; then echo "detected (390, denormals lost in ordinary casts): $(tail -1 bf.den.out)"
  else echo "MUTATION NOT DETECTED (390, denormals lost in ordinary casts), rc=$rc"; fail=1; fi
fi
