# Faster exact lowerings (2026-12)

Lowerings that were exact but slow, or that left a library call to LLVM. Sections 1 to 4 give the
bits of the instruction for every MXCSR rounding mode, DAZ and FTZ setting (exception flags are not
modelled). Section 5 does not: the f32 FMA needs MXCSR.RC at round to nearest. Each lowering has a
mutation that proves that its test can fail.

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

## 4. pclmulqdq without PCLMUL: integer multiplies

Before, `swarog.clmul64` was a loop of 64 iterations over the bits of one operand (about 2,200
instructions executed). Now it is T. Pornin's method from BearSSL (`ghash_ctmul64.c`,
`ghash_ctmul.c`, MIT; THIRD_PARTY_NOTICES): an integer multiply of two operands that keep only
every 4th bit adds the partial products of a column, and while a column has at most 15 terms its
sum does not carry into the next kept bit, so the kept bit is their XOR. Each operand is split into
4 such parts; the product bits `k mod 4` come from the 4 pairs of parts whose classes add up to
`k mod 4`, and are masked out of their sum. No loop, no branch, no table.

| Target | Helper (`helpers/src/clmul.rs`) | Multiplies | Instructions in `swarog.clmul64` (LLVM 19, `-O2`) |
|---|---|---|---|
| 64-bit (core2, x86-64) | `clmul_ct64`: 16 64 x 64 -> 64 `imul` give the low half (a low column has at most 15 terms); the high half is the low half of the product of the bit-reversed operands, reversed and shifted right by one | 32 `imul` | 215 |
| 32-bit (pentium-m) | `clmul_ct32`: 16 32 x 32 -> 64 multiplies give a whole 64-bit product (a column has at most 8 terms); 64 x 64 by Karatsuba from 3 of them, no bit reversal | 48 (`mul`, and `pmuludq` where LLVM pairs them) | 285 |

On 32-bit targets a 64-bit multiply is three multiplies, so the 32-bit method needs fewer. The
helper is selected by the target triple (`i386`/`i686` against `x86_64`), not by the CPU.

Constant time holds if the multiply is constant time. BearSSL's "Constant-Time Mul" page rates
32 x 32 -> 32 and 32 x 32 -> 64 constant time on all Intel x86 from the P6 / Pentium M on, and
64 x 64 -> 64 (`imul r64`) in 64-bit mode on Core 2. The `ct` group checks the helper in IR on
x86-64 and 32-bit (before and after `-O2`), and in the final machine code of core2, x86-64 and
pentium-m: 0 conditional jumps, no indexed memory operand, no library call (`__muldi3`).

Speed (LLVM 19, run alone on an idle i5-3450, minimum of 7 runs; 256 independent
products for the throughput, a chain where each product needs the previous one for the latency):

| ns per pclmulqdq | throughput, before | after | | latency, before | after | |
|---|---|---|---|---|---|---|
| core2 (64-bit) | 90.5 | 21.4 | 4.2x | 91.7 | 23.0 | 4.0x |
| pentium-m (32-bit) | 101.2 | 35.7 | 2.8x | 106.1 | 34.4 | 3.1x |
| native `pclmulqdq` (for scale) | 2.98 | | | 4.37 | | |

This is code for old CPUs run on Ivy Bridge, not timings of a Core 2 or Pentium M. On 32-bit,
LLVM's SLP vectorizer pairs half of the multiplies into `pmuludq`; without it (`-fno-slp-vectorize`)
the helper has 432 instead of 285 instructions and took about 52 ns (not on an idle machine).

Tests:

- `crypto/pclmul` on all 11 rungs against SDE Westmere: the 12 imm lines, a new line over all 256
  imm8 values (64 random pairs each) and a line over edge operands (0, all ones, every single bit,
  every 4th bit, alternate bits, masks; all 7,744 pairs with the 4 half selections).
- `crypto/clmul_bulk` (`test/clmul_bulk.c`): the lowered code and the instruction in one program,
  10^7 random pairs (each with the 4 half selections and one of the 256 imm8 values in turn, a
  quarter sparse x dense and a quarter edge x random) and 38,416 edge pairs, 50.16 million products,
  for core2 `-O2`, x86-64 `-O0`, pentium-m `-O2` and `-O0`. It runs natively on a host with
  PCLMULQDQ (the hardware is the oracle), otherwise under SDE Westmere with 10^5 pairs.
- `cargo test`: both helpers against a bit-by-bit model, edge pairs and 10^6 random pairs
  (`SWAROG_CLMUL_N=50000000` for more; run once with 5 x 10^7).
- Mutations 60 (the mask of one bit class left out: 64 and 32-bit), 61 (the high half not shifted
  by one after the reversal: 64-bit) and 62 (the Karatsuba middle term without the low product:
  32-bit). Mutations 17 and 18 (imm half selection, a data-dependent branch rejected by the
  checker) still apply.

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

Rounding mode: the fast path and the round-to-odd path both add in double under the caller's MXCSR,
and TwoSum needs round to nearest. With a directed MXCSR.RC the result is not guaranteed to be the
directed one or the nearest one. The integer helper (`SWAROG_FMA_IMPL=int`, and targets without
SSE2) always rounds to nearest even.

New test data in `fp_equiv.c`: ties on the denormal grid (`a*b = 2^-150 - 2^-182`, `c` an odd
multiple of 2^-149: in double the sum rounds to a midpoint of two denormal floats while the exact
value is not one). Mutations 50 (no midpoint test) and 51 (denormal results on the fast path).

## 6. pshufb without SSSE3, vpermd / vpermps without AVX: no address from the index

Native shuffles take the same time for every index, and code for cryptography relies on that.
The earlier lowering for these CPUs extracted elements by a variable index, which the backend
turns into a load from a computed stack address. Now every byte (or dword) is compared with
`index XOR position` against each fixed permutation `P[K][J] = A[J XOR K]` and the results are
combined with AND and OR: no branch and no address depends on the index.

The constant-time checker rejects a vector element access by a secret index. `test/ct_shuffle.c`
is checked in IR before and after `-O2` and as machine code for core2, x86-64 and pentium-m (no
conditional jump, no indexed memory operand). Mutations 70 (index bit 7 ignored) and 71 (index bit
3 compared by `vpermd`) must be found by the equivalence test.

Measured on the i5-3450, LLVM 19, built for plain x86-64 and run on the i5; five interleaved
rounds, three timings per process, so the range covers all of them:

| kernel | before, ns | after, ns |
|---|---|---|
| `pshufb`, 128 bit | 13.1 to 14.6 | 7.3 to 9.4 |
| `vpermd`, 256 bit | 5.0 to 5.6 | 6.9 to 8.2 |

So `pshufb` became faster and `vpermd` slower. The slower `vpermd` is kept: the property matters more
than the time on CPUs without AVX.

## Measurements (2026-12-21, steps 2, 3 and 5)

i5-3450 (Ivy Bridge), LLVM 19, `kq --class measure --allow-noise`, base = the plugin of dev with
step 1, three interleaved rounds, median (min-max). Kernels from the inventory microbenchmark (one
instruction per loop iteration, ns per instruction, lowered for the rung and run on the i5):

| kernel | rung | before | after |
|---|---|---:|---:|
| vpermd 256 | ivybridge | 3.72 (3.51-3.84) | 1.91 (1.80-1.98) |
| vpermps 256 | ivybridge | 3.74 (3.56-3.85) | 1.91 (1.80-1.98) |
| psadbw 256 | ivybridge / core2 / pentium-m | 5.76 / 6.16 / 8.14 | 0.97 / 0.97 / 0.97 |
| vcvtph2ps 256 | core2 / pentium-m | 5.85 / 6.64 | 4.68 / 5.11 |
| vfmadd 256 (f32) | ivybridge / core2 / pentium-m | 15.1 / 27.3 / 28.5 | 9.3 / 12.8 / 12.8 |
| pmaddwd 256 | all | 0.97 | 0.97 (alone it was already legalized well; see below) |

`fma_bench.c` (ns per multiply-add; "always" = `SWAROG_FMA_IMPL=odd-always`, the code before):

| data | ivybridge before | ivybridge after | core2 before | core2 after |
|---|---:|---:|---:|---:|
| dot product, random | 1.64 (1.59-2.38) | 1.16 (1.13-1.42) | 3.19 | 1.56 |
| dot product, all sums 0 | 1.66 | 1.13 | 3.18 | 1.55 |
| dot product, all sums denormal (worst case) | 10.79 | 11.57 (+7 %) | 21.50 | 21.77 (+1 %) |
| element-wise, normal results | 3.02 | 1.37 | 3.89 | 1.68 |
| element-wise, half the vectors with a denormal result | 3.08 | 2.15 | 3.80 | 2.80 |
| element-wise, all denormal results | 2.98 | 2.92 | 3.77 | 3.88 (+3 %) |

The worst case (every result denormal, so every vector takes the exact path after the test) costs
up to 7 % more; any other mix gains. The midpoint test also fires on exact sums of short operands
(products of halves): ggml's `ggml_vec_dot_f16` on random half data gains 1.6x (2.69 vs 4.21 ns
per element), where skipping the test would give 1.06; telling an exact sum from a rounded one
there needs the TwoSum the fast path avoids.

**BitNet b1.58 2B-4T, tg32** (5 interleaved rounds, tok/s): `fma-unfused` 10.62 (10.32-11.71) before,
12.39 (11.43-12.52) after, the hand-written SSSE3 kernel 13.06 (12.77-14.44). The gain is the
`pmaddwd` of llamafile's `tinyBLAS_I2S_AVX` (step 2; linking only that object file changes the
speed). With exact FMA: 1.92 (1.85-1.93) before, 1.88 (1.86-1.90) after. Swapping object files
shows the whole difference to `fma-unfused` is in `vec.cpp`, whose FMA kernels are 1.6 to 1.7x
faster in isolation, yet generation speed does not move; not explained yet.
