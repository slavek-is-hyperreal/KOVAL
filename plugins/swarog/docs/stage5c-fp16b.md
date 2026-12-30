# Stage 5C, package fp16b: FP16 conversions, compares, classification, complex numbers

Code: `lib/lower/fp16b.inc`; rules: `rules/fp16b.automagicon`; tests: `test/groups/fp16b.sh`,
`test/fp16b_*.c`, mutations `test/groups/fp16b-mutation.sh` (240..247, 250..257, and 138 of float512). Targets need SSE2.
Half to float, float to half, the lane view of half values and the rounding operand are the shared
functions of [fp16a](stage5c-fp16a.md) (`fp16ToF32`, `fp16FromF32`, `fp16Lanes`, `fp16StaticRc`); classification is `lowerF512Special` and the
fused steps of the complex operations are `f512FmaHalfCore`, both of `lib/lower/float512.inc`.

## Conversions

| instructions | how |
|---|---|
| half to 16, 32, 64-bit integers, signed and unsigned (`vcvt[t]ph2w/uw/dq/udq/qq/uqq`, `vcvt[t]sh2si/usi`) | half to float (exact), then to a signed 32-bit integer: `cvtps2dq` for MXCSR.RC, `cvttps2dq` for the truncating forms, `roundps` first (or integer code below SSE4.1) for embedded rounding. A finite half is at most 65504, so the one value `0x80000000` means NaN or infinity; every destination type, its range check and its integer indefinite value follow from the rounded 32-bit value |
| integers to half (`vcvtw2ph`, ... `vcvtsi2sh`) | the integer is clamped to +-2^17 (everything from 65536 up overflows alike, in every rounding mode), converted to float (exact), and the float converted to half: the only rounding |
| half to float and double (`vcvtph2psx`, `vcvtph2pd`, `vcvtsh2ss/sd`) | exact; a signalling NaN is quieted; a half denormal is used whatever MXCSR.DAZ says |
| float to half (`vcvtps2phx`, `vcvtss2sh`) | `fp16FromF32`, as `vcvtps2ph`: with F16C that instruction, else integers. MXCSR.DAZ applies to the source, FTZ does not flush a half result |
| double to half (`vcvtpd2ph`, `vcvtsd2sh`) | integers, from the double itself, rounded once. Never through float |

The generic forms clang writes for some intrinsics (`sitofp`, `uitofp`, `fcmp` on half) are not
`llvm.x86` calls; the existing handling of half instructions covers them, and the tests include
them on every rung.

## Plain C on `_Float16`, strict flags, inline asm

In a function compiled for AVX512-FP16 whose target lacks it, the pass also writes what is no `llvm.x86` call
(`f16bFixFunction`; findings 4.1 to 4.4 of the adversarial review, tests `fp16b/cast`, `fp16b/caststrict` and
`badactor/4.*`):

| code | without the pass |
|---|---|
| `(_Float16)` of a double | a library call that ignores MXCSR.DAZ, and on i386 the rounding mode |
| `(_Float16)` of an integer, also in a loop or a vector | LLVM 18 and 19 give a NaN for `unsigned` below 2^31 on Ivy Bridge; -0 for 0 when rounding down |
| arithmetic, compares, conversions and fused forms under `-frounding-math` or `-ffp-model=strict` | library calls, or two roundings |
| a vector of `_Float16` as an operand of inline asm | clang stops: no register class |

**Sign operations** (`-x`, `fabs`, `copysign`, and the program's own integer forms of them) keep all bits, also of
a signalling NaN. LLVM 16 to 20 computes those on a scalar or a short vector through float; a last pass (`swarog-half-sign`) writes
them in integers in modules with code compiled for AVX512-FP16. `-fabs(x)`, which clang writes with two
conversions, is joined as in a native build; under the strict flags it quiets, as there.

**Rounding to integral values under the strict flags** gives the right values, but raises other exception flags than
the instruction, like every lowering here ("Limits").

**Static rounding in constrained intrinsics** (`round.upward` and so on, from `#pragma STDC FENV_ROUND`) is not
looked at: MXCSR decides. LLVM's Language Reference, "Constrained Floating-Point Intrinsics": a mode that does
not match the one at run time "results in undefined behavior", so it is a promise and no request. The native
build of clang 23 for AVX512-FP16 behaves the same (`test/badactor5_fenv.c`).

**A target without SSE2** gets a refusal, also where clang writes no intrinsic (`a / b` on `_Float16`).

On targets with F16C a loop of integer casts is not vectorized: the last step must be `vcvtps2ph` itself, because
LLVM joins the two casts to one again, and that one is the faulty one. Other functions of the mathematics library
on `_Float16` under the strict flags stay as LLVM does them.

## Compares and classification

`vcmpsh`, `vcomish`, `vucomish`: the half values as floats, compared with the predicate (bit 4 of
the immediate only chooses which NaNs signal, and exception flags are not modelled).
`vfpclassph/sh`: integer tests of the bit pattern (the float512 classification on the half format). On
targets without F16C the optimizer may turn such a test back into `fcmp half`; the test checks that no
library call is left.

The C functions return the flags of `vcomish`/`vucomish` as an `int`; code that reads EFLAGS from
inline assembly is not an intrinsic and is not lowered.

## Complex numbers

A pair is (real, imaginary) in a 32-bit lane, masks and embedded rounding apply per pair. Two
fused steps, each rounded to half (SDM Vol. 2C VFCMADDCPH/VFMADDCPH):

    t.re = a.re * b.re + c.re            t.im = a.im * b.re + c.im
    r.re = t.re -/+ a.im * b.im          r.im = t.im +/- a.re * b.im      (vfmul.. / vfcmul..)

The intermediate result is a half (it can overflow or lose bits that the second step would have
cancelled). NaN selection in each step, as measured on the emulator: the factor from `a`, then the
one from `b`, then the addend. The products have no addend in the first step: it is a plain
multiplication, so a zero keeps its sign. Masked pairs come from `c` (multiply-add) or `src`
(multiply) or are zero; the scalar forms take bits 32..127 from `a`.

## Differences in the sources

The SDM's opcode table for VF[C]MADDCPH and VF[C]MULCPH (and the scalar forms) says that the VFMADD/VFMUL
encodings use the conjugate of the third operand and the VFCMADD/VFCMUL ones do not. Its pseudocode says
the opposite (the "c" forms are the conjugate ones). The lowering follows the pseudocode, and the
emulator agrees with it.

## Where Intel SDE 10.17 differs

0 * infinity with a NaN addend: the emulator gives the default NaN, the SDM (and the processors, see
[float512](stage5b-float512.md)) the addend. The lowering follows the SDM. The complex test never
builds that case; `fp16b_complexnan.c` holds it against values derived from the SDM. The complex test
also never has a NaN and an infinity in one block, so mixes of the two rest on those four cases and on
the tests of the shared fused core.

## Names only Rust calls

`llvm.x86.avx512fp16.mask.cmp.ph.{128,256,512}` (clang writes `fcmp`) and the 128 and 256-bit
`llvm.x86.avx512.{s,u}itofp.round` of 16 and 32-bit sources (clang writes `sitofp`). `fp16b_rust.ll`
calls them from IR: compares with all 32 predicates, the conversions with the rounding operand 4 only
(their instructions have no embedded rounding).

## Cost

Static instruction counts for one function with one 512-bit (or scalar) operation, LLVM 23, `-O2`:

| operation | core2 | haswell |
|---|---|---|
| half to int32, 16 lanes (`vcvtph2dq`) | 100 | 6 |
| the same to uint16 with embedded rounding, 32 lanes | 794 | 24 |
| half to int64, 8 lanes | 90 | 16 |
| int32 to half, 16 lanes, embedded rounding | 294 | 12 |
| int64 to half, 8 lanes, embedded rounding | 224 | 16 |
| half to float, 16 lanes | 97 | 5 |
| float to half, 16 lanes | 429 | 4 |
| double to half, 8 lanes | 1087 | 492 |
| fpclass, 32 lanes | 334 | 113 |
| `vcomish` | 59 | 7 |
| complex multiply, 16 pairs | 16578 | 4499 |
| complex multiply-add, 16 pairs | 20429 | 5531 |
| complex scalar multiply-add | 1213 | 602 |

The complex operations are exact integer emulations (two fused steps per half), not fast paths. The first
step of a product is a plain multiplication and could use `fp16Arith` of fp16a; not done.

## Limits

- MXCSR exception flags are not modelled (as elsewhere in the pass).
- Memory broadcast forms arrive as ordinary vector operands and need no handling.
- The oracle is Intel SDE (Sapphire Rapids). The test programs gave the same answers on four real Xeon machines with
  AVX512-FP16 (GitHub, 2026-12-23), before the repairs of the review; `fp16b_cast.c` was not run on one.
