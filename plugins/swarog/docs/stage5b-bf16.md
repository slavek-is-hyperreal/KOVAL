# Stage 5B, package bf16: AVX512_BF16 and AVX-NE-CONVERT

Code: `lib/lower/bf16.inc`. Rules: `rules/bf16.automagicon`. Tests: group `bf16`
(`test/groups/bf16.sh`, `test/bf16_*.c`), mutations 190 to 210.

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

None of these instructions reads or writes MXCSR, and no result of a lowering depends on the
caller's MXCSR (the dot product sets its own value and restores it): no rounding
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

## bfloat values on targets without AVX512_BF16

LLVM 18 to 23 keep a `bfloat` as a float on a target without bf16 hardware: passing,
returning or blending `__m128bh` calls `__truncsfbf2` per element, which quiets NaNs and
flushes denormals. With AVX-NE-CONVERT alone the values stay, but instruction selection
has holes (no blend, no broadcast: a compiler crash). So after the lowering, where the
target has SSE2 and no AVX512_BF16, no `bfloat` is left but the operands of native
instructions:

- Inside functions and in memory a `bfloat` is an `i16`, a vector of bf16 a vector of
  `i16`. No optimization can see a floating-point value in it.
- Where the calling convention needs a floating-point type (arguments, returns, calls,
  varargs) it is a `half`, which the x86 psABI passes like `bfloat`. Every such value
  crosses an empty asm, so the optimizer never derives the integer from the half. Without
  it InstCombine writes a sign mask as `fabs half`, which the backend computes through
  float (finite bf16 numbers that read as signalling NaNs change), and a bit test as a
  class test of a half.
- A function whose calls are all in the module (internal, or an inline function or template
  of C++, its address not taken, no `musttail`, not named by assembly text) takes and returns
  `i16`: no `half` and no asm. Small inlined helpers therefore cost nothing and their loops
  vectorize (`bf16_loops.c`). An inline C++ function becomes internal; every object that
  uses it has its own copy. Helpers that other objects can call keep `half` in their
  signature, and after inlining into a loop the asm still stops the vectorizer there.
- The asm reads and writes no memory, so it is merged, hoisted and dropped like any pure
  operation. Under MemorySanitizer it is not instrumented: a struct with an unset member
  may cross it, and an unset `__bf16` passed through a call is not reported later.
- Overloaded intrinsics (masked moves, vector insert and extract) get their `i16` form.
  Vector operands of inline asm are vectors of `i16`, scalar ones `half`,
  also for the members of a struct result (several outputs).

Operations that compute with a `bfloat` are first written the way the backend does them:
operands become floats, the operation is done in float, the result is converted back with
`__truncsfbf2` (`__truncdfbf2`, `__truncxfbf2`, `__trunctfbf2` from the wider types), or
with an integer sequence in functions compiled for bf16 and on targets with AVX-NE-CONVERT.
Both round to nearest even and keep denormals; the zero that `vcvtneps2bf16` gives for a denormal
belongs to the intrinsics only ([guarantees.md](guarantees.md#bfloat16)). A native clang build for AVX512_BF16
uses the instruction for ordinary casts and loses them
([llvm-project#221052](https://github.com/llvm/llvm-project/issues/221052)); `fuzz-bf16` prints such a difference
as `NATREF`, which is no error, and `bf16_ir.c`
gives its native oracle no denormal float to cast. The generated comparisons (`matrix/x86/tested-*.json`) hold no such
case: their conversions to bf16 are the intrinsics. The operations of AVX10.2 on `__m128bh` (`_mm_add_pbh` and the like) are ordinary
arithmetic in clang's IR, so they keep denormals too, where the instructions give zero.
`fneg`, `fabs` and `copysign` are bit operations. Strict operations
(`-ffp-model=strict`: conversions from and to float, double and integers, arithmetic,
compares; integers go to `bf16` through `float`, as in the native build of LLVM 23), `atomicrmw` `xchg`, `fadd`, `fsub`, `fmax`, `fmin`,
`__builtin_constant_p` and `__arithmetic_fence` are accepted. Refused, with a message: an
intrinsic on `bfloat` that is not in that list (reductions, for example), other atomic
operations, a `bfloat` result of `callbr`.

`nnan`, `ninf` and `nofpclass` are removed from what becomes half: bf16 numbers from 2^121
up read as half are infinities or NaNs. Function attributes such as `no-nans-fp-math`
stay: nothing but the call boundary sees the half.

The test programs `bf16_plain.c`, `bf16_fast.c` and `badactor2_*.c` are compared with
their native builds or check themselves.

With `-ffp-model=strict` the native build of LLVM 18 converts such sums with the half
functions (`__truncsfhf2`), so its values are wrong and the lowered object needs
`__truncsfbf2`, which the native one does not.

Limits:

- Objects built with and without SWARog interoperate: `__bf16` and `__m128bh` are passed
  in the same places with all 16 bits (checked with LLVM 18 at `-O2`, x86-64 and i386,
  both directions). Code built without SWARog may still change a value on the way: the
  native build of LLVM 18 quiets a signalling `__bf16` passed on the stack.
- The native build of LLVM 18 itself converts a scalar `__bf16` argument to float and
  back (flushing denormals, quieting NaNs); the lowered code keeps the bits. The test
  `bf16_ir.c` compares scalars only on values where both agree.
- The native builds of LLVM 18 and 19 at `-O0` convert a returned `__bf16` a second time (it
  pass the bf16 bits to `__truncsfbf2` as a float), so a function such as
  `__bf16 f(float)` returns zero to its caller (23 is fixed). The lowered code does not.
  The oracle of `bf16_plain.c` is therefore built with `-O2`.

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
