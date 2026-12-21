# Faster exact lowerings (2026-12)

Lowerings that were exact but slow, or that left a library call to LLVM. All of them give the bits
of the instruction for every MXCSR rounding mode, DAZ and FTZ setting (exception flags are not
modelled), and each has a mutation that proves that its test can fail.

## 1. No library calls below SSE4.1 and F16C

`roundps`/`roundpd` (`sse41.round`, `avx.round`) became `llvm.roundeven/floor/ceil/trunc`, and
clang itself emits `fpext half` for `vcvtph2ps`. Without SSE4.1 / F16C the backend turned each
into one call per element (`roundevenf`, `floorf`, `__extendhfsf2`, ...): slow, and a link error
in a program without libm or a recent libgcc.

| Operation | Replacement (SSE2, inline) |
|---|---|
| float, fixed direction | `cvttps2dq` truncates whatever RC is; then compare and add or subtract 1; the sign of the input is put back |
| double, fixed direction | \|x\| + 2^52 - 2^52 is one of the two integers around \|x\| (RC picks which); one compare corrects it to trunc; then as above |
| current direction | as before: x + copysign(2^23 or 2^52, x), and back |
| half to float | bits moved into place with the exponent rebased by +224, then one multiply by 2^-112 (exact; it also quiets a signalling NaN as the instruction does); a denormal half: (0.5 with m in the low bits) - 0.5 = m * 2^-24, exact, the sign of a zero result restored (under RC = down 0.5 - 0.5 is -0) |
| float to half | the integer algorithm of `vcvtps2ph` with MXCSR.RC, and MXCSR.DAZ for the input |

Two details of the instructions decide the form of the compares:

- `roundps` reads a denormal input as zero when DAZ is set, so the compares are floating point
  compares, which do the same.
- It ignores FTZ. `x - trunc(x) < 0` is therefore wrong: for a denormal x the difference is x and is
  flushed. The code compares x with trunc(x) (mutation 36).

In a function with loose floating-point attributes (`-ffast-math` in LLVM up to 20) the sequences go
into a separate function without these attributes.

Tests: `fp/round` (`test/round_equiv.c`, 8 MXCSR settings), mutations 36 to 40, and for every test
program and rung `test/check-new-symbols.sh`.

## 2. Half to float: one multiply

The first version of step 1 converted a half with integer operations and selected the NaN, infinity
and denormal cases. The method of M. Dukhan's FP16 library and of F. Giesen ("half to float done
quic") needs fewer instructions: the half's bits shifted into a float with the exponent 224 too
large, multiplied by 2^-112. The code is written from that description, not copied.

| (LLVM 19, core2 lowering run on the i5, 8 halves) | ns |
|---|---|
| step 1 (integer) | 5.7 |
| this version | 4.5 |

Exhaustive over all 65,536 halves and 8 MXCSR settings against vcvtph2ps (test `fp/round`).
Mutation 41: the sign of a zero result left as the subtraction gives it.
