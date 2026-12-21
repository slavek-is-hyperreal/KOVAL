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

Also in step 2: the 256-bit `pmaddwd` and `psadbw` became two native SSE2 instructions
(`split128` now takes the 128-bit intrinsic's own feature, SSE2 or SSSE3). The generic form of
`pmaddwd` with a constant multiplier of 1, as ggml and llamafile write the widening sum, was
legalized to sign extensions and shuffles instead of one instruction.

## 3. vpermd / vpermps on AVX

Before: eight variable-index extracts through the stack. Now, where the target has AVX: `vpermilps`
on the low 128-bit half copied to both halves and on the high half copied to both (each takes
`idx[1:0]` per element), and `vblendvps` picks the second where bit 2 of the index is set (shifted
to the sign bit; `blendv` reads only that bit). Nine instructions; data movement only, so MXCSR
and NaN payloads cannot matter. Proven over all 8^8 index patterns (random upper index bits,
signalling NaN data, MXCSR default and DAZ+FTZ) against the definition, and by `equiv/avx2`
under SDE `-ivb`. Mutations 52 (index bit 3 picks the half) and 53 (halves swapped).

## 5. f32 FMA: a fast path

The round-to-odd sequence (fixes-2026-12.md) computes `s = p + c` in double and a TwoSum error
term on every call. Rounding to double is monotonic, and every midpoint of two adjacent floats is a
double; so where `s` is not such a midpoint, `fptrunc(s)` is already the correctly rounded fused
result, and the odd fix-up can only matter at a midpoint. The fast path computes `s`, tests each
element, and branches:

| element | path |
|---|---|
| low 29 significand bits of `s` are 1 followed by 28 zeros (a float midpoint) | exact |
| 0 < \|s\| < 2^-126 (the float grid is coarser there: a denormal result) | exact |
| NaN (a NaN input or an invalid operation: the instruction's NaN rules) | exact |
| `s` = 0 (exact: p and c are multiples of 2^-298), infinity, everything else | `fptrunc(s)` |

One element on the exact path sends the whole vector there; the exact path is the previous code,
NaN rules included. The double compares are not changed by MXCSR.DAZ (`s` is never a denormal
double). Functions with loose floating-point attributes keep the previous code: the backend could
there turn `fptrunc(fpext(a) * fpext(b) + fpext(c))` into float arithmetic. `SWAROG_FMA_IMPL=odd-always`
turns the fast path off.

New test data in `fp_equiv.c`: ties on the denormal grid (`a*b = 2^-150 - 2^-182`, `c` an odd
multiple of 2^-149: in double the sum rounds to a midpoint of two denormal floats while the exact
value is not one). Mutations 50 (no midpoint test) and 51 (denormal results on the fast path).
