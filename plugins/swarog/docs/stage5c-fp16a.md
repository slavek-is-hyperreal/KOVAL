# Stage 5C, package fp16a: AVX512-FP16 base and arithmetic

Code: `lib/lower/fp16a.inc`; tests: groups `fp16a` and `fp16a-mutation`, programs `test/fp16a_*.c`.
Targets need SSE2.

## Shared functions for the other FP16 packages

All in `lib/lower/fp16a.inc` (include order: after `float512.inc`). Half values travel as `<N x i16>`
(N = 1 for a scalar), N a power of two up to 32.

| Function | What |
|---|---|
| `fp16Lanes(B, V)`, `fp16Value(B, I, Ty)` | half, `<N x half>` or `_Float16` scalar to `<N x i16>` and back |
| `fp16ToF32(B, T, H)` | half to float as `vcvtph2ps`: exact, signalling NaN quieted, DAZ and FTZ without effect. F16C on the target: the instruction; else integer and exact float steps |
| `fp16FromF32(B, T, F, Rc)` | float to half as `vcvtps2ph`, rounded once. `Rc` 0..3 static, -1 MXCSR.RC at run time. NaN quieted with its payload cut; FTZ without effect; a denormal float source reads as zero under MXCSR.DAZ. Without F16C: integer lanes, no per-lane variable shift |
| `fp16Rc(B)`, `fp16RcValue(B, Rc)` | MXCSR.RC at the insert point as `i32`; the same for a static `Rc` |
| `fp16StaticRc(X, operand)` | the rounding operand of an intrinsic: -1 for "current direction" (bit 2), else 0..3 |
| `fp16NaNs(B, R, {A, Bv, ...})` | the NaN rules of FP16 instructions on a result `R`: the first NaN operand quieted, else the default NaN 0xFE00 |
| `fp16Arith(B, T, Fp16Op::Add/Sub/Mul/Div/Sqrt, A, Bv, Rc)` | the whole operation on `<N x i16>` |
| from `float512.inc` | `f512Mask(B, k, N)`, `f512Scalar(B, lane0, upper, src, k)`, `f512Lane0(B, V)`; `f512Round` with `F512Half` rounds an exact integer or double value once |

Do not pass half or `i16` vectors through `exactFP` (it names its helper functions by float type only).

## Why one rounding is enough

The float operation between the two conversions may run in any rounding mode, also in the one the
compiler folds constants with:

* a product of two halves is exact in float;
* a sum is exact in float after one step: an operand below 2^-12 of the binade of the other one only
  says on which side of the other the sum lies, so it is replaced by 2^-13 of that binade;
* an inexact quotient is more than one float ulp away from every half value and midpoint;
* 0/0 is not divided at all: it is set in integers. LLVM (18 to 23) takes the quotient of two lanes it knows to be zero
  for zero, not for a NaN, so `_mm512_div_ph(x, x)` after `_mm512_zextph256_ph512` gave 0 (finding 4.5, mutation 224);
* so is an inexact square root, with one exception: a root can lie just below a midpoint
  (`sqrt(4094/1024)` is 2^-24 below `4095/2048`), so that `sqrtss` rounding up lands on it. No root of a
  half is a midpoint, so a float root with a midpoint's bits is moved one float down.

So only the last step rounds, with the mode of the instruction. No float value in between is a denormal,
so MXCSR.DAZ and FTZ cannot act (FP16 instructions ignore both). The sign of an exact zero sum is set
from the mode. NaN operands and invalid results are set in integers.

Generic half arithmetic in a function compiled for AVX512-FP16 (clang writes `_mm512_add_ph` as a plain
`fadd`) takes the same code on targets without F16C; with F16C the backend converts by itself. Square
root and the vector reductions of half values are expanded there too (without this each element called a
conversion function of the run-time library).

## Trial: multiply through float or in 16-bit lanes

Two ways without F16C, both exact. `-swarog-fp16-mul=int` selects the second.

* **float** (default): 4 elements per step: half to float, `mulps`, float to half in integers.
* **int**: 8 elements per step: 16-bit significands, `pmullw` and `pmulhuw`.

Proof (2026-12-23): all 2^32 pairs in the four rounding modes against the integer reference of
`test/fp16a_allpairs.c`, no difference; the two ways and the F16C path give the same checksum list.

Time per element of `_mm512_mul_ph` over 4096 elements (static binaries, best of 7, two runs, on an
AMD EPYC Genoa: code compiled for the named CPU, not that CPU):

| target | float | int |
|---|---|---|
| x86-64 | 2.53 to 2.68 ns | 3.06 to 3.19 ns |
| core2 | 2.41 to 2.48 ns | 3.00 to 3.13 ns |
| nehalem | 2.21 to 2.27 ns | 2.59 to 2.67 ns |
| sandybridge | 2.15 to 2.35 ns | 2.82 to 2.84 ns |

The float way wins on every target, although it handles half as many elements per register: the integer
way spends most of its instructions on the variable shifts of denormal operands and subnormal results,
which SSE and AVX have no instruction for in 16-bit lanes.

## Arithmetic by name

`add`, `sub`, `mul`, `div`, `sqrt`, `min`, `max`: the 512-bit packed forms with their rounding operand,
the scalar forms (masked, zero-masked, with rounding), and `min`/`max` of 128 and 256 bits. The packed 128
and 256-bit arithmetic reaches the pass as generic IR. A static rounding is honoured whatever MXCSR.RC
says. `min` and `max` work on the bits: the second operand, unchanged, when either is a NaN or both are
zeros.

The native build of `_mm_mask_sqrt_sh` and `_mm_maskz_sqrt_sh` in the current direction (LLVM 23) emits
`vsqrtsh` with its two sources swapped, because clang writes the call as generic `llvm.sqrt`. The lowered
build follows the IR, so the test leaves these two out (their static roundings are compared).

## Proof for operations with two operands

`test/fp16a_allpairs.c` runs `add`, `sub`, `mul`, `div`, `min`, `max` on all 2^32 pairs against a reference
in integers that shares no code with the lowering. One block is one first operand with all 65536 second
operands; each line holds the block, a checksum of its 65536 results and the number that differ from the
reference, so that two complete runs, also on two machines, are compared line by line (`cmp`). Modes 0 to 3
are MXCSR.RC; modes 8 to 11 are the embedded roundings while MXCSR.RC says "up" (another code path).

Build for a target without FP16, then run in parts (blocks `first`, `first + step`, ...):

```
clang -O2 -mavx512fp16 -Xclang -disable-llvm-passes -emit-llvm -c fp16a_allpairs.c -o ap.bc
SWAROG_TARGET_CPU=core2 opt -load-pass-plugin=<plugin> -passes=swarog-lower ap.bc -o ap-core2.bc
clang -O2 -march=core2 ap-core2.bc -o ap
./ap mul 0 0 65536 > mul.rn
```

Blocks are independent, so the parts can run beside each other. Estimate from 1024 blocks of each
operation (4-core development machine, core2 build, 2026-12-23): one mode of all 2^32 pairs takes about
70 core-seconds for `add`, `sub` and `mul`, 115 for `div`, 15 for `min` and `max`. A complete run (`add`,
`sub`, `mul`, `div` in 8 modes, `min`, `max`) is about 45 core-minutes there; the test server is faster
(all pairs of `mul` in one mode: 6 to 7 s on 6 cores). **The complete run has not been made yet**; so far
all pairs were run for `mul` in modes 0 to 3, and samples of every operation and mode.

## Fused multiply-add

`llvm.fma` on half (clang writes the current direction so) was lowered before
([float512](stage5b-float512.md)); added here: `vfmadd.ph.512` and `vfmadd.f16` with a rounding operand and
`vfmaddsub.ph` of 128, 256 and 512 bits. The masked, mask3, zero-masked and negated forms (`fmsub`,
`fnmadd`, `fnmsub`, `fmsubadd`) are `fneg` and `select` around these. The same integer core
(`f512FmaHalfCore`) computes all of them: the exact value, rounded once; a NaN is never negated, and a NaN
addend wins over 0 * infinity, as real processors do (SDE 10.17 does not: the test keeps that case out;
`float512_fmaspecial.c` holds it).

## Special functions

`vrndscaleph/sh`, `vreduceph/sh`, `vgetexpph/sh`, `vgetmantph/sh`, `vscalefph/sh`: the AVX-512 code of
[float512](stage5b-float512.md) with the half format; FP16 has no DAZ and no FTZ, and the lanes travel as
`i16`.

`vrcpph/sh`, `vrsqrtph/sh`: Intel states only an error bound. Intel SDE returns, for all 65536 inputs,
`rcp14`/`rsqrt14` of the value as a float, rounded to half with ties away from zero; that is what is
computed, with the integer `rcp14` of SWARog. MXCSR has no effect. Real processors with AVX512-FP16
(four Xeon machines of two models on GitHub, 2026-12-23) return the same for all 65536 inputs; another maker's could return other
approximations within the bound, as AMD and Intel do for `rcp14`.

## Cost

Instructions in the object for one 512-bit call (32 lanes), `-O2`, LLVM 23, static count:

| operation | core2 | haswell |
|---|---|---|
| add, mul, div | 1823, 1376, 1351 | 24 (the backend's own, through float) |
| sqrt, min | 1164, 116 | 158, 40 |
| fmadd | 10748 | 2852 |
| getexp, rndscale, scalef | 3560, 3261, 7671 | 1021, 1011, 1921 |
| rcp (a table load per lane) | 5330 | 1651 |

The fused and special functions are exact emulations in 64-bit integer lanes, not fast paths.

## Mutations

| Number | Mutation |
|---|---|
| 210 | rounding to half ignores MXCSR.RC |
| 211 | ties round up, not to even |
| 212 | a subnormal result forgets the sticky bits |
| 213 | the multiply in 16-bit lanes loses bits of a subnormal result |
| 214, 215, 216 | add without the tiny-operand step; sign of an exact zero; the second NaN wins |
| 217 | reassociable reductions taken in element order |
| 218, 219 | min and max give the first operand for a NaN; embedded rounding replaced by MXCSR.RC |
| 220 | a square root rounded up onto a midpoint stays there |
| 221 | `fmaddsub` subtracts in the odd lanes |
| 222 | `rcp` and `rsqrt` round ties down |
| 224 | half 0/0 is left to the float division |
| 225 | reductions of an odd length forget the last element |

## Limits

* MXCSR exception flags are not modelled.
* On targets with F16C the backend, not SWARog, does the half arithmetic that clang writes as generic IR.
  Under `-ffast-math` its division there is an estimate (as the native fast build divides through
  `vrcpph`), with other results. On targets without F16C the lowered arithmetic stays exact.
* The native build's masked scalar square root in the current direction is not compared (see above), and
  the constant-operand test takes any two NaNs as equal.
* Embedded rounding and MXCSR need SSE2 on the target.
