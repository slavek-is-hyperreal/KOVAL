# Stage 5B, package mem512: gather, scatter, half conversions, FMA with embedded rounding

Code: `lib/lower/mem512.inc`; rules: `rules/mem512.automagicon` (and `avx512.fma-round`, `avx512.fma-addsub` in
`rules/fma.automagicon`); tests: groups `mem512` and `mem512-mutation`.

## What is lowered

| instructions | how |
|---|---|
| gather and scatter, 128, 256 and 512 bits (48 shapes, each under the `.mask.` name clang writes and the integer-mask name Rust calls) | `llvm.masked.gather` / `llvm.masked.scatter` with alignment 1. Address: base + sign-extended index × scale in 64 bits, truncated to the pointer width |
| `mask.vcvtps2ph.128/.256/.512`, `mask.vcvtph2ps.512` | with F16C on the target the VEX conversion, 8 elements at a time; else the integer code of the F16C lowering. Immediate bit 3 and the SAE operand only suppress exceptions |
| `avx512.vfmadd.*`, `avx512.vfmaddsub.*.512` with a rounding operand other than 4 | target with FMA: `vfmadd231` and its relatives in one inline `asm` with the `ldmxcsr` around it. Else: integer helpers `swarog_fma_rc_f32/f64` (the exact value in `u128`, rounded once) |
| `avx512.{s,u}itofp.round` of 2 and 4 int64 | the conversion of `float512.cvt-round` (the instructions have only the MXCSR rounding) |

## Behaviour

* **Masked-off elements** of a gather or scatter are never accessed: the test puts their addresses into
  `PROT_NONE` pages. Elements of a result above the number of indices are zero.
* **Overlapping scatter elements** are written from the lowest to the highest, whole or partial overlaps.
* **Faults.** Hardware reports a fault of a gather or scatter with the elements below the faulting one
  complete (and, for a gather, their mask bits cleared, so that the instruction can be restarted). The
  lowered code is a sequence of single loads and stores from the lowest element up: the elements of a
  scatter below the faulting one are written and none above (hardware may also complete some above). A
  signal handler does not see a partly filled destination register or mask, and the faulting instruction is
  an ordinary load or store. On a target with AVX2 the backend may use `vpgather*` for a gather instead.
* **Embedded rounding** overrides MXCSR.RC; MXCSR.DAZ and FTZ still apply
  (FTZ: a result that is tiny after rounding becomes a zero of its sign, also when it is exact). MXCSR is
  the same afterwards. NaN results follow the other FMA lowerings: the first NaN of a, b, c, quieted,
  never negated; 0 × ∞ without a NaN gives the default NaN.
* **Exception flags** are not modelled. The hardware forms with embedded rounding raise and flag nothing;
  so does the `asm` for a target with FMA, but the integer path compares NaN operands and computes infinite
  cases with plain SSE operations, which can set MXCSR flags (and trap where the program unmasked an
  exception). The tests do not compare the flags.
* The **half conversions** with an SAE operand raise no exception natively; the lowerings use ordinary
  SSE operations or `vcvtps2ph` with an immediate, so they can trap where the program unmasked "invalid"
  (`_mm512_cvt_roundps_ph` on haswell, `_mm512_cvt_roundph_ps` at `-O0`).
* Rounding operand 4 (current direction) is unchanged: what the lowerings then do with MXCSR.RC
  and DAZ is item 2 of [Known limitations](../README.md#known-limitations-and-known-bugs).
* The opt-in `fma-unfused` does not apply to the forms with embedded rounding.
* The embedded-rounding and MXCSR-reading code needs SSE2 on the target.

## Cost

Static instruction counts for one 512-bit call, `-O2`:

| operation | core2 | haswell |
|---|---|---|
| gather ps, 16 elements | 155 | 105 |
| scatter ps, 16 elements | 139 | 93 |
| `vcvtps2ph`, 16 elements | 899 | 5 |
| `vcvtph2ps`, 16 elements | 93 | 6 |
| `fmadd_round_ps` | 279 and one helper call (about 420 instructions) per element | 38 |
| `fmadd_round_pd` | 206 and one helper call per element | 38 |

## Comparison and mutations

The oracle is real AVX-512 hardware where the processor has it, else Intel SDE `-skx`; the FMA and int64
oracles are the instructions themselves in inline `asm` (which NaN wins depends on the operand roles, and
a compiler may pick another form for an intrinsic). Rungs: core2, x86-64, ivybridge, haswell, pentium-m
32-bit, at `-O0` and `-O2`.

| mutation | what breaks |
|---|---|
| 180 | gather and scatter ignore the mask |
| 181 | dword indices zero extended |
| 182 | scatter from the highest element down |
| 183 | masked gather gives zero instead of the source |
| 184 | masked half conversions ignore the source |
| 185, 186, 187 | integer FMA: rounding nearest, FTZ ignored, DAZ ignored |
| 188, 189 | hardware FMA: rounding not set, MXCSR not restored |
| f512 131 (cvt64) | int64 to float rounds to nearest whatever MXCSR says |

`mem512_const.c` repeats the operations with constant operands and compares with the same ones on values read
at run time. The pass has no mutation for it: `test/run-tests-selftest.sh` (part of the mutation run, needs the
SDE) makes one constant wrong on the haswell rungs, and also breaks a build, adds an output line, changes the
exit status and empties the oracle output; `run-tests.sh` must report each.
