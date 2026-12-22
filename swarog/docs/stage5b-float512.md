# Stage 5B, package float512: floating point

Code: `lib/lower/float512.inc`, rules `rules/float512.automagicon`, tests `test/groups/float512.sh`
and `test/float512_*.c`.

## Fixes of the stage 5A findings

| Finding | Fix | Test |
|---|---|---|
| FP16 `llvm.fma` went to the `double` helper (R1) | rule `float512.fma-half` (name `llvm.fma.half`): the exact value of `a*b+c` in integers, rounded once with MXCSR.RC. Applies in functions compiled for a fused multiply-add; with AVX512-FP16 on the target it stays native | `equiv/fmahalf` |
| `vcvtps2ph` with a rounding immediate ignored MXCSR.DAZ (R3) | DAZ applied for every immediate | `equiv/ps2ph` |
| unsigned to floating point gave -0 for 0 under round-down (R4, and the same effect of LLVM's expansion for 32 and 64-bit sources) | in functions compiled for AVX-512, targets without it: the result goes through memory and `fabs`. On 32-bit targets 64-bit integers are converted in integers, because LLVM uses the x87 unit there, which ignores MXCSR.RC | `equiv/u2f` |
| FMA4 intrinsics called libm `fma`/`fmaf` on targets without FMA | the FMA rules apply to functions compiled for FMA4 too | `equiv/fma4` (the oracle build computes with FMA3: SDE has no FMA4) |
| `_mm_femms` without 3DNow! was kept | `emms` (LLVM 18; later LLVM has no 3DNow!) | group check |
| intrinsics of 64-bit mode in a 32-bit module | refused with "requires a 64-bit target", also when the CPU has the feature, unless a rule lowers them (`crc32.64.64`, the BMI 64-bit forms) | group checks, one of them against `matrix/x86` |

Facts found on the way, from Intel SDE (`-spr`):

- the FP16 fused forms give the default NaN for 0 * infinity even when the addend is a NaN (the float and
  double forms return the addend);
- in the scalar FP16 forms, which of two NaN factors comes out depends on the operand order the compiler
  chooses for the instruction, so two native builds do not agree; the test does not use two NaN factors there.

## Mutations

| Number | Mutation |
|---|---|
| 130 | `vcvtps2ph` ignores DAZ with a rounding immediate |
| 131 | unsigned conversions keep -0 |
| 132 | the half fused multiply-add ignores MXCSR.RC |

## Limits

- MXCSR exception flags are not modelled (as elsewhere in the pass).
- The half fused multiply-add is scalar integer code per element (about as costly as the integer FMA helper).
