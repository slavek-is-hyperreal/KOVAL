# Stage 5B, package bf16: AVX512_BF16 and AVX-NE-CONVERT

Code: `lib/lower/bf16.inc`. Rules: `rules/bf16.automagicon`. Tests: group `bf16`
(`test/groups/bf16.sh`, `test/bf16_*.c`), mutations 150 to 162.

## What is lowered

| llvm.x86 names | C functions | Needs natively |
|---|---|---|
| `avx512bf16.dpbf16ps.{128,256,512}` | 9 (`_mm*_dpbf16_ps`, masked, zero-masked) | AVX512_BF16 (+VL below 512) |
| `avx512bf16.cvtne2ps2bf16.{128,256,512}` | 9 | the same |
| `avx512bf16.cvtneps2bf16.{256,512}`, `mask.cvtneps2bf16.128` | 9 with `_mm_cvtness_sbh` | the same |
| `vcvtneps2bf16{128,256}` | `_mm*_cvtneps_pbh`, `_mm*_cvtneps_avx_pbh` | AVX-NE-CONVERT, or AVX512_BF16+VL |
| `vcvtne{e,o}{bf16,ph}2ps{128,256}`, `vbcstne{bf16,sh}2ps{128,256}` | 12 | AVX-NE-CONVERT |

23 names, 42 C functions. All of them work on every rung from pentium-m (32-bit) up; the
lowerings need SSE2; below it every operation is refused.

## Semantics

None of these instructions reads or writes MXCSR, and no lowering does: no rounding
control, no DAZ or FTZ of the caller, no exception flag, no trap. The tests run every
operation under nine MXCSR values (all four roundings, DAZ, FTZ, all of them, every
exception unmasked, every flag already set) and hash MXCSR after it.

| Instruction | Rule | Checked on |
|---|---|---|
| `vdpbf16ps` | per 32-bit lane: `acc += a_odd*b_odd`, then `acc += a_even*b_even`, each one fused multiply-add; denormal inputs (accumulator too) are zero; a result tiny after rounding is zero; round to nearest even. NaN: first operand of the even pair, then second, then of the odd pair, then the accumulator; invalid gives `0xFFC00000` | SDE -spr and an AMD EPYC Genoa (4 million random lanes and named cases, identical) |
| `vcvtneps2bf16`, `vcvtne2ps2bf16` | round to nearest even (the carry may give infinity); denormal float gives a signed zero; NaN keeps its upper bits and is quieted. `cvtne2ps`: the second operand gives the low half | SDE -spr; all 2^32 inputs against the documented rule on the Genoa |
| `vcvtne*bf162ps`, `vbcstnebf162ps` | the bf16 bits become the upper half of the float; nothing is quieted, denormals stay | SDE -lnl and -srf |
| `vcvtne*ph2ps`, `vbcstnesh2ps` | the value of the half; denormal halves give their value whatever DAZ is; NaN quieted | SDE -lnl and -srf without DAZ; the documentation under DAZ |

The product of two bf16 values is exact, so fused and unfused differ only where the
product leaves the range of float: `-inf + 2^128*2` stays `-inf`, and a product of
`2^-150` still moves an accumulator of `2^-126`. The processors fuse, and so does the
lowering.

**SDE and denormal halves under DAZ.** SDE 10.17 (-lnl and -srf) gives a zero for a
denormal half in `vcvtne*ph2ps` and `vbcstnesh2ps` when MXCSR.DAZ is set. Intel's manual
says these instructions do not consult MXCSR and do not treat such inputs as zero, and
`vcvtph2ps` in the same SDE agrees with that. SWARog follows the manual. No processor with
AVX-NE-CONVERT was available to decide it. The equivalence test therefore does not hash
the half conversions under DAZ; `bf16_ne.c -DKAT` checks every half and every bf16 value
in every mode against the documented result.

## The dot product helper (for TDPBF16PS)

`bf16MulAddSeq(X, Acc, {{a0, b0}, {a1, b1}, ...})` is `Acc + a0*b0 + a1*b1 + ...` per
lane in the order given, each step fused, with the input, rounding and NaN rules above.
Operands are `<N x i32>` of float bits, `N` a multiple of 4. `VDPBF16PS` is one call with
two terms (odd pair, even pair); more terms and `bf16Add` are written for AMX and have no
caller and no test yet. `TDPBF16PS` accumulates the even and the odd products of a
row separately from zero, adds the two (`bf16Add`) and adds that sum to the destination.

The arithmetic is one inline asm between two `ldmxcsr` (round to nearest, FTZ, all
exceptions masked, then the caller's value again): `vfmadd231ps` with FMA, else
multiply and add in double and `cvtpd2ps` per step, where rounding twice cannot differ
from fusing. DAZ on the inputs and the NaN results are integer operations.

## Integer tests behind an optimizer

The bits of float inputs pass through an empty asm (`bf16Opaque`) before the integer
NaN and denormal tests (inside `bf16MulAddSeq` for its operands). Without it InstCombine writes such a test as `fcmp`, which raises
invalid on a signalling NaN (a trap, when unmasked) and obeys DAZ.

## bfloat values on targets without bf16 hardware

LLVM 18 to 23 keep a `bfloat` as a float on such a target: passing, returning or
blending `__m128bh` calls `__truncsfbf2` per element, which quiets NaNs and flushes
denormals. After the lowering, where the target has neither AVX512_BF16 nor
AVX-NE-CONVERT, every `bfloat` of the module becomes `half`: the backend keeps its 16 bits
and the x86-64 psABI passes both in the same registers. Instructions that only move a
value (loads, stores, calls, selects, shuffles) just change type. Every other operation is
first written the way the backend does it: operands become floats, the operation is done
in float, the result is converted back with `__truncsfbf2` (`__truncdfbf2` from double,
`vcvtneps2bf16` in functions compiled for bf16). `fneg`, `fabs` and `copysign` are bit
operations. An operation that is not covered is refused. `nnan`, `ninf` and `nofpclass`
are removed from what becomes half: bf16 numbers from 2^121 up read as half are
infinities or NaNs.

The test programs `bf16_plain.c` (plain `__bf16` arithmetic, compares, casts,
classification) and `bf16_fast.c` (`-ffast-math`) are compared with their native builds
(mutations 161 and 162). LLVM 19 and 23 use a kept promise to turn an exponent test in
`bf16_fast.c` into false; LLVM 18 does not, so mutation 162 looks for the promises in the IR.

Limits:

- Objects built with and without SWARog interoperate: `__bf16` and `__m128bh` are passed
  in the same places with all 16 bits (checked with LLVM 18 at `-O2`, x86-64 and i386,
  both directions). Code built without SWARog may still change a value on the way: the
  native build of LLVM 18 quiets a signalling `__bf16` passed on the stack.
- The native build of LLVM 18 itself converts a scalar `__bf16` argument to float and
  back (flushing denormals, quieting NaNs); the lowered code keeps the bits. The test
  `bf16_ir.c` compares scalars only on values where both agree.
- The native build of LLVM 18 at `-O0` converts a returned `__bf16` a second time (it
  passes the bf16 bits to `__truncsfbf2` as a float), so a function such as
  `__bf16 f(float)` returns zero to its caller. The lowered code does not. The oracle of
  `bf16_plain.c` is therefore built with `-O2`.

## Not done

- `TDPBF16PS` (AMX) stays refused; the helper above is its arithmetic.
- The AVX10.2 bf16 names of LLVM 20 and later (arithmetic, compare, min/max, `ipcvt`).

## Cost

Instructions per C function (the whole function, `-O2`):

| Function | core2 | ivybridge | haswell |
|---|---|---|---|
| `_mm_dpbf16_ps` | 129 | 94 | 75 |
| `_mm512_dpbf16_ps` | 579 | 360 | 174 |
| `_mm_cvtneps_pbh` | 31 | 17 | 24 |
| `_mm512_cvtne2ps_pbh` | 277 | 156 | 84 |
| `_mm256_cvtneeph_ps` | 60 | 38 | 29 |
| `_mm256_cvtneebf16_ps` | 5 | 6 | 3 |

The two `ldmxcsr` of a dot product are the slow part of it in a loop.
