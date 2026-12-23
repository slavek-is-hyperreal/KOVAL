# Stage 5B, package float512: floating point

Code: `lib/lower/float512.inc`, rules `rules/float512.automagicon`, tests `test/groups/float512.sh`
and `test/float512_*.c`.

## Fixes of the stage 5A findings

| Finding | Fix | Test |
|---|---|---|
| FP16 `llvm.fma` went to the `double` helper (R1) | rule `float512.fma-half` (name `llvm.fma.half`): the exact value of `a*b+c` in integers, rounded once with MXCSR.RC. Applies in functions compiled for a fused multiply-add; with AVX512-FP16 on the target it stays native | `equiv/fmahalf` |
| `vcvtps2ph` with a rounding immediate ignored MXCSR.DAZ (R3) | DAZ applied for every immediate | `equiv/ps2ph` |
| unsigned to floating point gave -0 for 0 under round-down (R4, and the same effect of LLVM's expansion for 32 and 64-bit sources) | in functions compiled for AVX-512, targets without it: vector casts (at this point of the pipeline they come from intrinsics) and the casts in the intrinsics' header wrappers go through memory and `fabs`. A scalar cast written in user code is left alone (the fix would stop vectorization; like other generic floating point it may differ under a non-default MXCSR). On 32-bit targets 64-bit integers are converted in integers, because LLVM uses the x87 unit there, which ignores MXCSR.RC | `equiv/u2f` |
| FMA4 intrinsics called libm `fma`/`fmaf` on targets without FMA | the FMA rules apply to functions compiled for FMA4 too | `equiv/fma4` (the oracle build computes with FMA3: SDE has no FMA4) |
| `_mm_femms` without 3DNow! was kept | `emms` (LLVM 18; later LLVM has no 3DNow!) | group check |
| intrinsics of 64-bit mode in a 32-bit module | refused with "requires a 64-bit target", also when the CPU has the feature, unless a rule lowers them (`crc32.64.64`, the BMI 64-bit forms) | group checks, one of them against `matrix/x86` |

Facts found on the way, from Intel SDE (`-spr`):

- an emulating SDE 10.17 gives the default NaN for 0 * infinity in the FP16 fused forms even when the addend is a
  NaN. Processors return the addend (Xeon 8573C, 6973P-C, 6975P-C, 2026-12-23), as in the float and double forms, and
  the replacement follows them; `float512_fmaspecial.c` holds the table of real processors and needs no SDE;
- in the scalar FP16 forms, which of two NaN factors comes out depends on the operand order the compiler
  chooses for the instruction, so two native builds do not agree; the test does not use two NaN factors there.

## AVX-512 F, VL and DQ floating point below AVX-512

201 `llvm.x86` names (683 C functions of the LLVM 18 catalogue); targets need SSE2.

| What | How |
|---|---|
| add, sub, mul, div, sqrt, min, max with embedded rounding or "suppress all exceptions" | the SSE instructions, in one inline `asm` with the `ldmxcsr` around them: nothing orders a plain `fadd` against `ldmxcsr`, so the optimizer could move it out. Current direction: no switch. An embedded rounding also masks all exceptions (for the duration) |
| double to float, float to double | `cvtpd2ps`, `cvtps2pd` and the scalar forms, the same way |
| compares with a predicate (masked, scalar, `comi`, packed) | `fcmp`; predicates as `cmpps` |
| float to signed 32-bit integers, signed 32-bit integers to float | the SSE2 conversions, which have the same rounding, DAZ and indefinite value |
| float to and from unsigned 32-bit and 64-bit integers | integer code (`f512ToInt`, `f512Round`); MXCSR.RC and DAZ are read at run time; out of range: the integer indefinite value (all ones for unsigned) |
| rndscale, reduce, range, getexp, getmant, scalef, fixupimm, fpclass | integer code over the fields (`f512Decode`) |
| rcp14, rsqrt14 | the algorithm and tables of Intel's reference implementation `recip14.c` (BSD-3-Clause, see `THIRD_PARTY_NOTICES`), in integers; DAZ and FTZ obeyed, rounding control not used |

The oracle is real AVX-512 hardware where the test machine has it (AMD Zen 4), else Intel SDE Skylake-X.
`rcp14` and `rsqrt14` always use SDE: AMD processors return other approximations than Intel's (both within the
documented error).

Behaviour found on the way (SDE): `range` with two quiet NaNs returns the first one with the sign control applied;
the scalar `fixupimm` takes its upper elements from the second operand; `reduce` subtracts with the immediate's
rounding mode, which decides the sign of a zero.

Left refused: the AVX-512F and VL half conversions (`mask.vcvtph2ps.512`, `mask.vcvtps2ph.128/.256/.512`);
`rcp28`, `rsqrt28`, `exp2` (AVX512ER, another package); embedded rounding of the fused multiply-add
forms (as before). LLVM 18 finding, not in SWARog: the native build of `_mm_mask_sqrt_round_ss` with the current
direction emits `vsqrtss` with its two sources swapped (clang writes the call as generic `llvm.sqrt`); the lowered
build follows the IR, so the test leaves that one form out.

Cost, instructions in the object for one call, 16 lanes (Haswell target, static count, straight-line code):
add with rounding 34, scalar 20, compare 9, `cvtpd_epi64` 285 (8 lanes), `cvtps_epu32` 535, `getmant` 319,
`getexp` 531, `range` 397, `fixupimm` 458, `rndscale` 548, `rsqrt14` 950, `rcp14` 805, `reduce` 1333,
`scalef` 1526, FP16 fused multiply-add 2835 (32 lanes). These are exact emulations, not fast paths.

## Mutations

| Number | Mutation |
|---|---|
| 130 | `vcvtps2ph` ignores DAZ with a rounding immediate |
| 131 | unsigned conversions keep -0 |
| 132 | the half fused multiply-add ignores MXCSR.RC |
| 131 (cvt) | int to float with embedded rounding uses nearest |
| 133, 134 | embedded rounding not set; MXCSR not restored |
| 135 | float to integer range one bit too narrow; compare predicate reduced to 3 bits |
| 136, 137 | rndscale ignores the scale; scalef ignores FTZ |
| 138 | range does not order -0 below +0; fpclass misses denormals; fixupimm has no +1 token |
| 139 | getmant exponent parity, getexp of zero; rcp14/rsqrt14 use the neighbouring table entry |

## Limits

- MXCSR exception flags are not modelled (as elsewhere in the pass).
- The half fused multiply-add is scalar integer code per element (about as costly as the integer FMA helper).
