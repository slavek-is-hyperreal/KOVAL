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
