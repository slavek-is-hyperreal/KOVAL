# What the lowerings promise

Decisions that still hold and that later changes must keep. They were first written in
the stage reports and the fix list of December 2026, which are now [archived](../../../archive/README.md)
and describe the past. Where this page and the code disagree, find out which one is wrong.

## Target features of a rewritten function

- The new `target-features` are the function's ISA features that the target has, its mode
  features (retpoline, speculative load hardening and the like), and then, last, its negations
  and those of the target (an explicit `-aes`, for example)
  (`rewrittenFeatures` in `lib/SWARogLower.cpp`). An ISA feature the target lacks is never
  added or kept; a negation is never dropped.
- An exception: where a rule accepts either of two features and the function has only the one
  the target lacks, the other one is added (`otherAlternatives`).
- A feature that the function has only by implication (`+avx2` alone means `ssse3`, too; rustc 1.81 writes it so) is
  written out if the target has it and its CPU name does not bring it (`TargetInfo::Extra`).
- `rdtscp` is not an LLVM feature. The pass derives it: SSE4.2 or SSE4a, the AMD CPUs listed in
  `hasRdtscp`, or an explicit `+rdtscp`. K8 counts as lacking it.
- LLVM does not list `aes` for Westmere to Broadwell and Silvermont, although they have AES-NI;
  `makeTarget` adds it for these CPU names. A part with AES fused off needs `-aes` in the target
  features or `SWAROG_LOWER_ALL=1`.

## Scalar instructions

- `crc32` is CRC32C (Castagnoli, reflected polynomial `0x82F63B78`) with no inversion. It is not
  the CRC-32 of zlib and gzip.
- `pcmpistr*` and `pcmpestr*`: all 128 values of the immediate are lowered; bit 7 is reserved and
  is an error.
- `pdep` and `pext` with a mask known only at run time loop over its set bits: **not constant
  time**, do not use them with secret masks. A constant mask becomes straight-line code.
- The pdep/pext and crypto helper functions are `linkonce_odr` hidden, not `internal`:
  interprocedural passes rewrite the arguments of internal functions.
- `tzcnt` on a target without BMI1 runs as `bsf` (the prefix is ignored). For input 0 the
  value differs (`tzcnt` gives the operand size, `bsf` leaves the destination undefined); for
  other inputs only the flags differ (`tzcnt` sets ZF when bit 0 is set and clears CF; `bsf`
  clears ZF and leaves CF undefined). LLVM emits `rep bsf` (the same bytes) for `cttz` and
  handles zero itself, so code compiled for such a target is safe. Code built for a processor
  with BMI1 may rely on `tzcnt`, and the bytes cannot tell: `check-isa.sh` and `scan-asm` print
  a note and fail only with `--strict`; `swarog doctor` accepts it (without looking at CPUID
  guards) and explains
  ([swarog-doctor.md](../../../docs/swarog-doctor.md)). Use `--strict` for a binary that may hold
  hand-written assembly.
- `lzcnt` on a target without LZCNT is always a finding: it runs as `bsr` and gives another
  number.
- TBM: Intel SDE does not emulate it, so the oracle is a reference implementation written from
  the AMD manual (`test/tbm_equiv.c`), anchored on the BMI1 `bextr` of real hardware or SDE.

## bfloat16

- An ordinary conversion to `__bf16`, `-x`, `fabs`, `copysign` and arithmetic keep denormal values, as C and IEEE 754
  say, whatever the program was compiled for. Only the `vcvtne*2bf16` intrinsics give a signed zero for a denormal
  float, as the instructions do. A native clang build for AVX512_BF16 (seen with LLVM 18, 19 and 23) also loses them in
  ordinary casts, so results may differ from it there
  ([llvm-project#221052](https://github.com/llvm/llvm-project/issues/221052)). Test: `test/bf16_denormal.c`.

## Crypto

- AES is bit-sliced and constant time by default. The S-box is the Boyar-Peralta depth-16
  circuit (J. Boyar and R. Peralta, *A Small Depth-16 Circuit for the AES S-Box*, IFIP SEC
  2012), written out from the paper, not copied from licensed code.
- The opt-in `aes-table` is faster and **not constant time**: the table index depends on the key.
- PCLMULQDQ is described in [fast-lowerings.md](fast-lowerings.md#4-pclmulqdq-without-pclmul-integer-multiplies).
  SHA-1 and SHA-256 use no table.
- What "constant time" claims: no branch, no `select`, no address, no shift amount and no division
  depends on the data. It is checked on the IR (`-swarog-ct-check`, which must reject `aes-table`) and on
  machine code (test group `ct`). It is not a timing proof for any processor, and no wall-clock
  (dudect-style) test was run. It assumes that multiplies take constant time.
- Key Locker is refused: wrapped keys cannot be emulated.

## FMA without FMA hardware

- NaN result: the first NaN of `a`, `b`, `c` in this order, quieted, never negated; an invalid
  operation without a NaN input gives the default NaN (`fmaNaN`).
- Two NaN multiplicands: native code is not stable (it depends on the 132/213/231 form the
  compiler picks), so the lowering follows the definition of the intrinsic. The same holds for
  an `fneg` that one compiler folds into the instruction and another does not: the i686 oracle
  of the Rust matrix returns a negated NaN there.
- f32 on a target with SSE2 is computed in double with rounding to odd (S. Boldo and
  G. Melquiond, IEEE Transactions on Computers 57(4), 2008); f64, and f32 without SSE2, use an
  integer helper. Without SSE2, x87 extended precision would break the error term.
  `SWAROG_FMA_IMPL=int|odd` forces one of the two, for tests and benchmarks.
- `fma-unfused` (opt-in) is a multiply and an add: two roundings, and other NaN bits.
- Rounding modes and exception flags: see [Known limitations](../README.md#known-limitations-and-known-bugs).

## x87 extended precision (32-bit targets without SSE/SSE2)

- On 32-bit x86 targets without SSE (`float`) or without SSE2 (`double`), code compiled for
  SSE/SSE2 or newer executes floating-point arithmetic on the 80-bit x87 unit.
- Default mode (`SWAROG_X87=fast`): keeps 80-bit intermediates for speed and emits one warning
  per module naming the affected types, plus the `x87` object in the JSON report. Integer-only
  modules and targets with SSE2 never warn.
- Exact mode (`SWAROG_X87=exact`, `[swarog] x87 = "exact"`):
  - For `float`, every computed result is stored to and loaded from a 4-byte `volatile` stack slot,
    which rounds the 64-bit x87 significand to the 24 bits of `binary32`: `+`, `-`, `*`, `/`, `sqrt`,
    `a * b + c` (two roundings), sums and products over a vector (`_mm512_reduce_add_ps`), integers of
    more than 24 bits, vector elements, constrained forms, and what a function outside the module returns.
    Because `64 >= 2*24 + 2 = 50` and `x86_fp80` has a 15-bit exponent, the double rounding of `+`, `-`,
    `*`, `/` and `sqrt` is innocuous for finite, subnormal, overflow, underflow and tie cases under
    round-to-nearest-even (Figueroa 1995; Roux 2014).
  - It happens at the end of the optimizer (pass `swarog-x87`, `lib/lower/x87.inc`), because the optimizer
    makes new `float` operations, for example of `(float)((double)a + (double)b)`. It covers every function
    without SSE, also one that was not compiled for SSE. With link-time optimization the linker may run the
    optimizer once more, after it: not covered. A `float` returned by `musttail` from outside is not either.
  - Functions of the C library (`sinf`) compute what that library computes; only their result is rounded.
  - Remaining NaN differences on x87: `fld m32fp` quietens a signalling NaN on load (with `#IA`
    masked, Linux default `0x037f`), and binary x87 ops choose the NaN with the larger
    significand rather than the first operand as SSE/AVX/AVX-512 do.
  - `double` is not exact yet (`64 < 2*53 + 2 = 108`); exact mode still warns for `double`.
