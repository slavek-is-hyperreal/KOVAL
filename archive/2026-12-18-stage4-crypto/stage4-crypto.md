# SWARog stage 4: the crypto branch (AES-NI, PCLMULQDQ, SHA-NI, VAES, VPCLMULQDQ)

Written at the end of stage 4 (2026-12-18). Later changes that touch this stage (see [fixes-2026-12.md](../2026-12-18-fixes-2026-12/fixes-2026-12.md)):

- The feature rules of the wide forms are exact now: `aesni.aes*.256` -> `vaes+avx`, `.512` -> `vaes+avx512f`, `pclmulqdq.256` -> `vpclmulqdq+avx`, `.512` -> `vpclmulqdq+avx512f` (before, `pclmulqdq.256/.512` mapped to `pclmul` and reached `llc` on Ivy Bridge and Haswell, which aborted); GFNI per width. Tests `crypto/opt+llc` and `table/feature`; `-swarog-debug-drop-rule=pclmulqdq.256` restores the old abort.
- The "Test results" section is the stage-4 snapshot. Current per-group counts are in the [README](../../plugins/swarog/README.md#verification); `ctest` has 14 tests now (the `fp` group was added).
- Mutation checks 19 to 27 (cmp, `vcvtps2ph`, FMA) were added after the crypto ones (13 to 18); they do not affect the crypto lowerings.
- `swarog.clmul64` has no loop now ([fast-lowerings.md](../../plugins/swarog/docs/fast-lowerings.md), section 4), and SHA-512, SM3
  and SM4 are lowered since stage 5B ([intext](../../plugins/swarog/docs/stage5b-intext.md)). Key Locker is still refused.

Everything below is lowered mechanically from a fixed semantics table and checked bit for
bit against the native instruction on an Intel SDE chip (AES / PCLMUL: `-wsm`, Westmere;
SHA: `-glm`, Goldmont, SDE executes `sha1rnds4` & co. natively there, `-cnl` and `-icl`
give the same hashes; VAES / VPCLMULQDQ: `-icl`, Ice Lake). Rungs: core2 (SDE `-mrm` and
native, `-O2`/`-O0`), x86-64 (SDE `-p4p`), ivybridge (SDE `-ivb`, plus "lower-all" rungs
that run the software path natively on the Ivy Bridge class host), pentium-m `-m32`
(SDE `-p4` and native).

## Inventory

`swarog/test/crypto_inventory.c` calls every intrinsic of `wmmintrin.h` (AES, PCLMUL;
`__wmmintrin_aes.h` / `__wmmintrin_pclmul.h`), `shaintrin.h`, `vaesintrin.h` and
`vpclmulqdqintrin.h` (256 and 512 bit). Compiled with
`-maes -mpclmul -msha -mvaes -mvpclmulqdq -mavx512f -mssse3 -msse4.1`, at `-O0` and `-O2`,
exactly these 24 names remain `llvm.x86.*` (the `crypto` test group compares the set; the table lists 12 AES round names in three widths, `aesimc`, `aeskeygenassist`, 3 PCLMUL names and 7 SHA names):

| `llvm.x86.` | Intrinsic | Needs on the target | Lowering |
|---|---|---|---|
| `aesni.aesenc`, `aesenclast`, `aesdec`, `aesdeclast` | `_mm_aes{enc,enclast,dec,declast}_si128` | `aes` | table: constant-time bit-sliced round |
| `aesni.aesimc` | `_mm_aesimc_si128` | `aes` | InvMixColumns, pure arithmetic |
| `aesni.aeskeygenassist` | `_mm_aeskeygenassist_si128` (imm8 must be constant) | `aes` | SubWord / RotWord / RCON |
| `aesni.aes{enc,enclast,dec,declast}.256` | `_mm256_aes*_epi128` | `vaes` | 2x the 128-bit lowering |
| `aesni.aes{enc,enclast,dec,declast}.512` | `_mm512_aes*_epi128` | `vaes` and `avx512f` | 4x the 128-bit lowering |
| `pclmulqdq` | `_mm_clmulepi64_si128` (imm8 constant) | `pclmul` | constant-time carry-less multiply |
| `pclmulqdq.256`, `.512` | `_mm256_`/`_mm512_clmulepi64_epi128` | `vpclmulqdq` (+`avx512f`) | 2x / 4x |
| `sha1rnds4`, `sha1nexte`, `sha1msg1`, `sha1msg2` | `_mm_sha1*_epu32` | `sha` | plain 32-bit arithmetic |
| `sha256rnds2`, `sha256msg1`, `sha256msg2` | `_mm_sha256*_epu32` | `sha` | plain 32-bit arithmetic |

Not in this stage: SHA-512 / SM3 / SM4 (`sha512intrin.h`, `vsha512*`, `vsm3*`, `vsm4*`: still
"Native only on a target that has the feature"), Key Locker (`aesenc128kl`, ... stay hard errors:
wrapped keys cannot be emulated).

One finding while testing: LLVM 18's CPU tables do not list `aes` for Westmere ...
Broadwell and Silvermont (`clang -march=ivybridge` does not define `__AES__`), although all of
them have AES-NI in hardware. Without a correction `SWAROG_TARGET_CPU=ivybridge` would lower
AES that the CPU executes natively, so `makeTarget` adds `aes` for these CPU names
(`westmere sandybridge ivybridge haswell broadwell silvermont slm corei7-avx core-avx-i core-avx2`),
the same way it already derives `rdtscp`. SKUs with AES fused off exist (some Pentium/Celeron);
`-swarog-target-features=...,-aes` or `SWAROG_LOWER_ALL=1` forces the software path.

## Design

All the computation of one intrinsic sits in an out-of-line helper function
(`swarog.aes.enc`, `swarog.clmul64`, `swarog.sha256rnds2`, ...; `linkonce_odr`, hidden,
`noinline`, in a comdat: same arrangement as the pdep/pext helpers of stage 3). Reasons: one copy
per translation unit instead of one per call site (a bit-sliced AES round is a few hundred
instructions), and a well defined unit for the constant-time checker.

### AES (default: constant-time, bit-sliced)

State and key are `<2 x i64>`; byte `i` of the vector is byte `i` of the block. One helper
per round function, exact SDM semantics:

* `aesenc`: `ShiftRows -> SubBytes -> MixColumns -> xor key`; `aesenclast` skips MixColumns.
* `aesdec`: `InvShiftRows -> InvSubBytes -> InvMixColumns -> xor key` (note: this is the
  order of the SDM, different from the inverse of `aesenc`; the key is added LAST, which is why
  the "equivalent inverse cipher" needs `aesimc` on the round keys); `aesdeclast` skips InvMixColumns.
* `aesimc` = InvMixColumns; `aeskeygenassist(src, imm)`:
  `dest = { RotWord(SubWord(X3)) ^ RCON, SubWord(X3), RotWord(SubWord(X1)) ^ RCON, SubWord(X1) }`,
  `X1 = src[63:32]`, `X3 = src[127:96]`, `RCON = zero-extend(imm8)`, `RotWord` rotates the word
  right by 8 bits.
* ShiftRows / InvShiftRows are constant byte shuffles.
* MixColumns works on all 16 bytes at once with SWAR: `out = xtime(a ^ rot1(a)) ^ rot1(a) ^
  rot2(a) ^ rot3(a)` (rot = rotation of the bytes inside every 4-byte column, a constant
  shuffle); `xtime` is shift / mask / three more shifts for the reduction (no table, no
  branch). InvMixColumns is the Daemen-Rijmen pre-step `a ^= xtime(xtime(a ^ rot2(a)))`
  followed by MixColumns.
* SubBytes: a single block is not a bit-sliced batch, so the 16 bytes are **transposed
  into 8 bit planes in a register**: plane `k` is `(v >> k) & 0x0101..01`, i.e. one bit per
  byte, all 16 bytes in one `<2 x i64>`. A boolean circuit then acts on all 16 bytes in
  parallel (SWAR on bytes): the Boyar-Peralta depth-16 circuit of the AES S-box
  (128 gates: 34 AND, 94 XOR / XNOR; a gate is one `pand` / `pxor`; XNOR is `pxor` with
  `0x0101..01`). The inverse S-box is `A^-1 o S o A^-1` (`S = A o inversion`, `A` the affine map): two
  affine layers around the same circuit (plane shifts and XORs only).

No secret-indexed table lookup, no data-dependent branch and no variable shift appears anywhere.

#### S-box circuit source and licence

Joan Boyar and René Peralta, *A Small Depth-16 Circuit for the AES S-Box*, IFIP SEC 2012
(IFIP AICT 376, pp. 287-298). The gate list in `sboxBP()` was written out from the
published circuit (T1..T27 top linear layer, M1..M63 shared non-linear middle, L0..L29 bottom linear
layer, S0..S7 outputs); it is not a copy of BearSSL's `aes_ct` (MIT), which uses the same circuit.
A circuit is a mathematical object of 128 gates; the licence situation is therefore the one of the
paper (no code licence applies) and nothing is adapted from a licensed source file. The
circuit was verified two ways before it entered the tree: against the S-box *computed from its
definition* (x^254 in GF(2^8) mod `x^8+x^4+x^3+x+1`, then the affine map) for all 256 inputs,
and in the test matrix against the hardware `aesenclast` / `aesdeclast` for all 256 inputs and 100k
random blocks, on every rung.

### Opt-in `aes-table` (not constant time)

`-swarog-allow=aes-table` (or `SWAROG_ALLOW=aes-table`) switches SubBytes to a 256-byte table
(`swarog.aes.tbl.sbox` / `isbox`, built from the S-box definition when the pass runs, no pasted
constants; `swarog.aes.tbl.*` helpers). Everything else (ShiftRows, MixColumns, key
addition) is identical. It is faster but the table index depends on the secret, so it is
vulnerable to cache-timing attacks. A warning is printed for every use, naming the function:

    swarog: warning: opt-in 'aes-table': lowering llvm.x86.aesni.aesenc in function f
      (via _mm_aesenc_si128): software AES uses secret-indexed S-box table lookups: it is NOT
      constant time (cache-timing side channel) (target core2)

Without the opt-in nothing is printed and nothing is slower than it has to be to stay
constant time: the default IS the constant-time version. (Stage 1 had made `aesni.*` an opt-in
that failed with "no implementation yet"; the classification is now `Native` for `aes`, and the
`aes-table` key only selects the S-box implementation.) The test group `ct` proves that the checker
rejects the table variant.

### PCLMULQDQ

`swarog.clmul64(a, b)` multiplies with integer multiplies on operands with holes, without a loop
(since 2026-12-21; before, a loop of 64 iterations over the bits of `b`). Method and numbers:
[fast-lowerings.md](../../plugins/swarog/docs/fast-lowerings.md#4-pclmulqdq-without-pclmul-integer-multiplies). LLVM 23 has
a generic `llvm.clmul`; the pass does not use it (it would leave the expansion to the backend).
The imm8 picks the quadwords of the operands
(`imm[0]` for `a`, `imm[4]` for `b`; `imm[3:1]` and `imm[7:5]` are ignored, tested). 256 / 512-bit
VPCLMULQDQ apply the same lowering to every 128-bit lane with the same imm.

### SHA-1 / SHA-256

Exact SDM pseudocode as plain 32-bit adds, rotates (`llvm.fshl/fshr`) and boolean functions on
the four lanes of a `<4 x i32>` (lane 3 = bits 127:96 is the first word): `sha1rnds4` (imm picks
`f` and `K`; four rounds, `E` is folded into `W0` by `sha1nexte` exactly as in the instruction),
`sha1nexte`, `sha1msg1/2`, `sha256rnds2` (two rounds; the implicit `xmm0` operand is the third
argument, `WK0 = lane 0`, `WK1 = lane 1`), `sha256msg1/2`. No table anywhere (the
round constants are in the immediate / in `xmm0`), so it is constant time by construction.

### VAES / VPCLMULQDQ

256-bit forms are two calls of the 128-bit helper (lane `L` of data with lane `L` of the key),
512-bit forms four; lanes are extracted and re-joined with constant shuffles.

## Constant-time verification

The claim is about the data path of the lowered helpers: no branch, no select, no address,
no shift amount and no division depends on the data. Three kinds of evidence, in the test group `ct`:

1. **Static taint walk** (`-swarog-ct-check`, or the pass `swarog-ct-check` after the optimizer):
   over every helper (`swarog.aes.*`, `swarog.clmul*`, `swarog.sha*`) all arguments are secret
   (except arguments named `pub*`: the `aeskeygenassist` imm8), taint propagates through every
   operand to a fixed point, and these are violations: conditional `br` / `switch` /
   indirect `br` on a tainted value, `select` with a tainted condition, a GEP index / load /
   store address that is tainted, a shift amount or a division operand that is tainted, masked
   memory intrinsics, a call to anything but an LLVM intrinsic or another checked helper. It runs
   (a) right after lowering and (b) after the whole `default<O2>` pipeline, for core2, x86-64 and
   ivybridge at `-O0` and `-O2` input, over all 17 helpers.
2. **The checker is tested on bad code.** The opt-in `aes-table` helpers MUST be rejected
   (`secret-dependent address (GEP index)`), and so must a clmul with a "zero operand" shortcut
   branch (hidden mutation 6, `conditional branch on secret data`), also after `-O2`.
3. **Machine code**: the final `-O2` object code of the clmul, AES (6) and SHA (5 sampled) helpers
   has 0 conditional jumps and no `[base+index*scale]` memory operand (`lea` is arithmetic and not
   counted), on core2, x86-64 and 32-bit pentium-m; the clmul has no library call (`__muldi3`).
   The 32-bit clmul helper is also checked in IR, before and after `-O2`.

What this does *not* cover: instructions whose latency depends on their operands on some
microarchitecture (`div`, denormals) are avoided by construction here (no division; the clmul
multiplies, and relies on `mul`/`imul` being constant time on Intel x86, see fast-lowerings.md), but no per-microarchitecture timing proof is claimed; and a
dudect-style wall-clock test was NOT run (timing on a shared machine is noise, and the task made it
informational only).

## Test results

Full `ctest` with SDE: 13 of 13 test groups pass (0 failures). Checks per group (from the run log):
equiv 924 (all equivalence), strip 12, neg 10, optin 5, scan 5, sse4 1226, bmi 726, feat 17,
tzcnt 47, table 5, **crypto 772** (738 equivalence checks), **ct 52**, mutation: all detected.
`check-isa` and `scan-asm` report 0 out-of-target instructions over every lowered rung binary.

Crypto equivalence groups (oracle -> rungs, each line of the test compared on every rung):
aes 264, pclmul 176, sha 162, aes_table (opt-in) 72, vaes 32, vpclmul 32. Rungs: core2 (`-mrm`,
native; `-O2`, `-O0`), x86-64 (`-p4p`, `-O2`, `-O0`), ivybridge (`-ivb` and "lower-all" software path run
natively and under SDE), pentium-m `-m32` (`-p4` and native). 100,000 random inputs per
instruction plus edge patterns.

Known answers, printed as 1 on the oracle and every rung: FIPS-197 appendix C AES-128/192/256
encrypt and decrypt (key schedule expanded with `aeskeygenassist`, decryption with `aesimc`), the
appendix A.1 last round key, the S-box and inverse for all 256 inputs, NIST SHA-1 and SHA-256
"abc", empty string and the 448-bit message, GCM test case 2 (GHASH + tag), small carry-less products.

Mutation checks (run-mutation.sh 13-18, each with a control that passes): S-box output bit
flipped, ShiftRows direction swapped, RCON off by one, SHA rotate amounts changed (sha1rnds4 and
sha256rnds2), pclmul imm half-select swapped (only imm 0x01/0x10 variants differ, 0x00/0x11 unaffected),
and a branching clmul rejected by the constant-time checker. All detected.

## Costs (instructions of the helper at final -O2)

| Helper | core2 | x86-64 | pentium-m (32 bit) | native |
|---|---|---|---|---|
| aesenc | 268 | 303 | 342 | 1 |
| aesenclast | 245 | 265 | 324 | 1 |
| aesdec | 424 | 440 | 522 | 1 |
| aesdeclast | 366 | 384 | 456 | 1 |
| aesimc | 54 | 60 | 63 | 1 |
| aeskeygenassist | 247 | 255 | 305 | 1 |
| pclmulqdq (no loop since 2026-12-21; before: 64 iterations, ~2200 executed) | 215 | 215 | 285 | 1 |
| sha1rnds4 | 56-72 | 60-76 | 60-80 | 1 |
| sha256rnds2 | 95 | 95 | 107 | 1 |
| sha1nexte / sha1msg1 / sha1msg2 | 11 / 5 / 16 | same | same | 1 |
| sha256msg1 / msg2 | 18 / 34 | same | same | 1 |

A full AES-128 block (10 rounds) costs roughly 2,700 instructions. These are instruction counts, not
timings (no benchmarking was done here; the clmul timings are in fast-lowerings.md).

## Open points

* LLVM trunk's `llvm.clmul` could replace the `swarog.clmul64` helper.
* Constant time is shown at the IR and instruction level; no dudect run (informational only, skipped).
* Key Locker is untouched (hard errors).
* Stage 5: lower SIMD rungs for Pentium M, then AVX-512.
