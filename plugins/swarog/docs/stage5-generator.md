# Stage 5A: how the full x86 matrix and the generated tests are made

The results are in [stage5-matrix.md](stage5-matrix.md) (generated). This file is the method and its
limits. Stage 5A adds no lowering.

## Sources

| Data | Comes from | File |
|---|---|---|
| Instructions, ISA sets, chips | Intel XED data files, tag v2026.11.29 (Apache-2.0), read by `tools/x86matrix/xed_inventory.py`; XED itself is not stored | `matrix/x86/inventory.json` |
| C intrinsics, parameters, features, immediates | the clang headers of one LLVM major, by compiling (`catalog.py`) | `matrix/x86/intrinsics-llvm<N>.json` |
| Instruction an intrinsic becomes | clang -O2 of a one-call function, decoded by `xed64` of the Intel SDE kit | same file, `instructions` |
| State on every rung | the pass and llc run on every intrinsic (`states.py`) | `matrix/x86/states-llvm<N>.json` |
| Instruction rows | the two above joined (`fullmatrix.py`) | `matrix/x86/instructions-llvm<N>.json` |
| Same-named Rust functions | names in `core::arch` of the toolchain named in the file (`rust_names.py`) | `matrix/x86/rust-names.json` |
| Test results, C | `gentest.py` | `matrix/x86/tested-llvm<N>.json` |
| Test results, Rust | `rust_gentest.py` | `matrix/x86/tested-rust-llvm<N>.json` |

No Intel document or pseudocode is read or stored.

"Instruction an intrinsic becomes" is what LLVM selects for a lone call with operands in registers. It
may differ from the instruction Intel's guide names (a shuffle may become a blend), and an instruction
that only other contexts produce is not listed. So "no intrinsic selects it" is a statement about this
method with this LLVM.

XED has no Pentium M chip; `PENTIUM4` (SSE2, no SSE3) stands for it in the instruction rows.

AMD: XED does know XOP, FMA4, TBM, SSE4a and 3DNow! (its `datafiles/amd`), so the inventory has
them. Intel SDE does not emulate the AMD-only ones: the generator has no reference for them on a host
without them ("no-oracle").

## The generated tests

One wrapper function per intrinsic and immediate: operands read from memory, the result written to
memory (no values pass in registers, nothing is constant). `gen_runtime.h` produces the operands by
type: integer edges at every element width, floating point specials (signed zeros, denormals, limits,
ties, conversion limits, infinities, quiet and signalling NaNs with payloads), moderate values, and
random bits. Without immediates (or with few), the first two data operands meet in every pair of
special values in every lane; further operands, and intrinsics with many immediates (down to 24 cases
per immediate, each a different part of the case list), only sample the pairs. Mask operands cycle
through all, none, single bits, alternating and random. All immediates are used where there are at most
256 combinations; above that a spread of 256 (`imm_sampled` in the catalogue). Pointer operands point
into a 768 byte block (256 bytes apart) that is part of the compared result. Gather and scatter index
operands are small non-negative numbers, so the accesses stay in the block. Intrinsics with floating point data run
also under round-down, round-up, round-toward-zero, FTZ+DAZ, FTZ and DAZ: a difference only there is reported
as `mismatch-mxcsr`.

The reference is the same source compiled without the pass, on the host when it has the features,
else under SDE (`-dmr`), at -O2 and -O0. If the two references disagree the intrinsic is
`oracle-unstable` on those inputs, and the lowered result counts as wrong only if it equals neither.

Masks (the only places where result bits are not compared):

| What | Why |
|---|---|
| upper part of `_mm256_cast*128_*256`, `_mm512_cast*128_*512`, `_mm512_cast*256_*512` | undefined by the definition of the intrinsic (the register's upper lanes are whatever was there) |
| results of `_bit_scan_*`, `__bsf*`, `__bsr*` for a zero operand | BSF and BSR leave the destination undefined for zero |

Nothing else is masked: not approximate reciprocals, not NaN payloads.

## The same tests in Rust

`rust_gentest.py` runs the functions of `core::arch` with the operand values, MXCSR modes and comparison described above; only
the calls are Rust. The lowered program is built as the server builds: by rustc, with the plugin through `-Z llvm-plugins`,
at opt-level 3. So the plugin must be the one built for that very rustc (the one in the Rust image). The reference is the
same Rust without the plugin at opt-level 3 and 0. A function with more than 256 combinations of immediates is run with 256
spread evenly over them; the row says so (`immediates`). `--break REGEX` spoils the result of a function, which must then fail.
FP16 runs there like everything else; AMX has a program of its own.

## AMX

`amx_gentest.py` (C and Rust) tests what `gentest.py` leaves out: a tile operation needs a configuration first, and a tile
holds 1 KB. One wrapper per function configures and loads the tiles, calls the function once and stores the result. 840 cases:
every kind of value under every MXCSR mode, shapes from 1 x 1 to full, strides of both signs, all tile numbers. Raw bytes are
compared, the configuration read back and the control bits of MXCSR included. `--break REGEX` spoils a function, which must then
fail. In Rust the second reference is built at opt-level 1: at 0 LLVM (18, 19, 23) gives tiles of different shapes one register and one
configuration, and the native `__tile_dp*` compute wrong sums. The reference is always the emulator, so run it on an Intel processor: on an AMD one SDE gives other NaNs of tiles.

**Where the emulator is wrong.** Rounding down, SDE 10.17 writes -0 into the elements that zero-masking leaves out of a 256 or
512-bit `vsubps`/`vsubpd` (add, mul, div and the 128-bit forms are right); an AMD EPYC (Genoa) writes 0, and so does the lowering. These functions were therefore compared with that
processor (2026-12-26), not with the emulator. When the two differ, a real processor decides.

A row says `cause` when **every** differing element is one of these known faults, decided by its operands:

| `cause` | Case | SDE 10.17 | Lowering | Evidence for the lowering |
|---|---|---|---|---|
| `emulnan` | FP16 fused forms, 0 * infinity + NaN | default NaN | the NaN of the addend | Intel's manual; for the plain forms real Xeons, for the complex ones the manual alone |
| `emulden` | `TDPFP16PS` and the complex tile products, a negative denormal destination and a sum of +0 | -0 | +0 | Intel's manual; for `TDPFP16PS` five real Xeons, for the complex ones the manual alone |
| `emulinf` | FP8 tile products with both infinities among the products | sometimes -infinity | NaN | IEEE 754 only; what a processor does is not known |

In a row, `real` lists [immediate, MXCSR mode] with a difference that is not one NaN for another.

## Not tested, by class

`gentest.py`, table `UNSUPPORTED`: prefetching gather and scatter, AMX tiles (see
"AMX" above), Key Locker, MXCSR access, system / random / time intrinsics, cache hints and
fences (no observable result), bit-test with an address-forming index, memory management,
`_undefined*`. A constant operand is never exercised, so code paths of the pass that need a constant
(the straight-line `pdep`/`pext` for constant masks) are not covered. 64-bit-only intrinsics are n/a on
the 32-bit rung.

## Running

```bash
python3 -I tools/x86matrix/gentest.py run --llvm 18 --plugin <so> --work <dir> \
    --rung core2,pentium-m-m32,ivybridge --sde $SDE/sde64 [--only REGEX] [-- -swarog-debug-...]
python3 -I tools/x86matrix/fullmatrix.py render    # after regenerating any data file
ctest -R swarog-x86                                # fast subset; SWAROG_X86_FULL=1 for all
```

SDE runs in its own process group and is killed above 3 GB resident memory or after 10 minutes. A
compiler crash is narrowed to the intrinsic by halving. A mismatch row records its origin (a SWARog
rule, or LLVM's legalisation of generic IR) and whether every differing element is a NaN on both
sides (`nan_only`).

A mismatch prints the first differing case (operands, lowered and native result). Known ones are listed
with their reason in `matrix/x86/known-mismatches-llvm<N>.json`, by name or by pattern; a run fails on
any other, and on a name listed there that no longer mismatches. A difference only under a non-default
MXCSR in generic IR is listed but does not fail: LLVM assumes the default floating point environment.

Run time: the MXCSR modes are round down, up, toward zero, FTZ+DAZ, FTZ and DAZ. Not combined: DAZ
with a directed rounding mode.

## Findings of stage 5A (tested with LLVM 18)

Fixed since (the rows below describe the state stage 5A found): the `inChunks` bug (first row, R2 and R5) by the
`fix-inchunks` branch; R1, R3, R4, the FMA4 row, the `_mm_femms` row by stage 5B
([stage5b-float512.md](stage5b-float512.md)). The "R" reproducers stay as regression programs.

Results (`tested-llvm*.json`, known differences) exist for LLVM 18 only. LLVM 19 and 23 have catalogues and states.

| What | Where | Reproducer |
|---|---|---|
| **Fixed 2026-12-22** (`fp/wide vectors in pieces`, mutation 83): silent wrong results, `inChunks` built invalid shuffles with four or more chunks (LLVM 18, 19, 23) | 16-wide or wider half and float, 8-wide double: half conversions and arithmetic, rounding | R5 |
| `llvm.fma` on FP16 (`_mm_fmadd_ph` and the family): the pass emits a call with `half` arguments to a `double` helper; `clang` then stops with "Cannot select" (hand programs with a runtime mask and without one, LLVM 18, 19, 23) | targets without FMA or AVX512-FP16 (core2, Ivy Bridge seen) | R1 |
| Invalid IR for a 16-wide `fpext` from half (`_mm512_mask_cvtph_ps` family): the same bug as the first row | targets without F16C | R2 |
| `vcvtps2ph` with a directed rounding immediate ignores MXCSR.DAZ (also LLVM 19, 23; equal since the run of 2026-12-31) | targets without F16C | R3 |
| Unsigned 32-bit to half gives -0 for 0 under round-down (repaired in stage 5C, [fp16b](stage5c-fp16b.md)) | targets without AVX512-FP16 | R4 |
| FP16 add and multiply: another NaN payload than native | targets without AVX512-FP16 | the `case` of `_mm_mul_ph` in `tested-llvm18.json` |
| FMA4 intrinsics (`_mm256_macc_ps`, `_mm_macc_pd`, ...) lowered for a CPU without FMA call libm `fma`/`fmaf`, not the exact helper (the FMA rule applies only in functions compiled for FMA). The program needs libm; results are not verified (no FMA4 reference) | core2, Ivy Bridge (checked), by construction every rung without FMA | `nm -u` of `_mm256_macc_ps` compiled with `-mfma4` and lowered for core2 |
| `_mm_femms` on a CPU without 3DNow!: the pass keeps it, llc cannot compile it; the support matrix says `native` | all rungs without 3DNow! | compile `_m_femms()` with the pass for core2 |

**Until 2026-12-22 an invalid-IR lowering did not stop a build.** `opt` verifies the module and aborts, which is why such
states say `crash`; `clang -fpass-plugin` does not verify and compiled the invalid IR. The pass now verifies what it lowered
and stops the build.

The cause of the first row was in `inChunks` (`lib/SWARogLower.cpp`): the loop that joins the chunks took the mask
length from a part it had already replaced. Fixed; R5 and R2 give the native values.

R5, `-mavx512fp16 -mavx512vl`, lowered for core2; native lanes 24..31 are `4400 4420 ... 44e0`, lowered prints
`4300 4340 4380 43c0` twice:

```c
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
__attribute__((noinline, target("avx512fp16,avx512vl"))) void f(const unsigned char *a, const unsigned char *b,
                                                                unsigned char *o) {
  __m512h x, y; memcpy(&x, a, 64); memcpy(&y, b, 64);
  __m512h r = _mm512_add_ph(x, y); memcpy(o, &r, 64);
}
int main(void) {
  unsigned short a[32], b[32], o[32];
  for (int i = 0; i < 32; i++) { a[i] = 0x3c00 + i * 0x40; b[i] = 0x3c00; }
  f((const unsigned char *)a, (const unsigned char *)b, (unsigned char *)o);
  for (int i = 0; i < 32; i++) printf("%04x%c", o[i], i % 16 == 15 ? '\n' : ' ');
}
```

The f64 FMA family differs under every non-default MXCSR mode (the documented limit of the exact
lowering); f32 FMA does not. `dpps`/`dppd` differ in NaN payloads (documented).

R1, `opt -passes=swarog-lower -swarog-target-cpu=ivybridge`:

```llvm
target triple = "x86_64-unknown-linux-gnu"
define half @g(half %a, half %b, half %c) #0 {
  %r = call half @llvm.fma.f16(half %a, half %b, half %c)
  ret half %r
}
declare half @llvm.fma.f16(half, half, half)
attributes #0 = { "target-features"="+avx2,+fma,+f16c" }
```

R2, `opt -passes=swarog-lower -swarog-target-cpu=core2`:

```llvm
target triple = "x86_64-unknown-linux-gnu"
define <16 x float> @f(<16 x i16> %a) #0 {
  %h = bitcast <16 x i16> %a to <16 x half>
  %e = fpext <16 x half> %h to <16 x float>
  ret <16 x float> %e
}
attributes #0 = { "target-features"="+avx512f" }
```

R3, `-mf16c`, lowered for core2. Native prints `round down 8000 0000   round up 8000 0000`, lowered
`round down 8001 0000   round up 8000 0001`:

```c
#include <immintrin.h>
#include <stdio.h>
int main(void) {
  volatile float in[4] = {-0x1p-149f, 0x1p-149f, 0, 0};
  _mm_setcsr(_mm_getcsr() | 0x40); /* DAZ */
  __m128i d = _mm_cvtps_ph(_mm_loadu_ps((const float *)in), _MM_FROUND_TO_NEG_INF);
  __m128i u = _mm_cvtps_ph(_mm_loadu_ps((const float *)in), _MM_FROUND_TO_POS_INF);
  printf("round down %04x %04x   round up %04x %04x\n", _mm_extract_epi16(d, 0), _mm_extract_epi16(d, 1),
         _mm_extract_epi16(u, 0), _mm_extract_epi16(u, 1));
}
```

R4, `-mavx512fp16 -mavx512vl`, lowered for core2. Native prints `0000 3c00`, lowered `8000 3c00`:

```c
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
int main(void) {
  volatile unsigned in[8] = {0, 1, 2, 3};
  unsigned short out[8];
  _mm_setcsr((_mm_getcsr() & ~0x6000) | 0x2000); /* round down */
  __m256i a; memcpy(&a, (const void *)in, 32);
  __m128h r = _mm256_cvtepu32_ph(a); memcpy(out, &r, 16);
  printf("%04x %04x\n", out[0], out[1]);
}
```

## Mutation sample

The output-changing mutations of `test/run-mutation.sh` (hidden options of the pass), run with `mutation.py` on
the generated tests of the intrinsics they touch: 33 of 36 detected.

| Mutation | Result | Intrinsics that differ / compared |
|---|---|---|
| crc zlib polynomial | detected | 8 / 8 |
| crc one bit | detected | 8 / 8 |
| pcmpstr aggregation 0 | detected | 9 / 14 |
| pcmpstr aggregation 1 | detected | 5 / 14 |
| pcmpstr aggregation 2 | detected | 5 / 14 |
| pcmpstr aggregation 3 | detected | 5 / 14 |
| bextr length off by one | detected | 4 / 6 |
| bzhi index >= width | detected | 2 / 2 |
| pdep bit order | detected | 2 / 2 |
| pdep/pext constant mask shift | MISSED | 0 / 5 |
| pext result position | detected | 2 / 3 |
| aes S-box bit | detected | 3 / 6 |
| aes ShiftRows direction | detected | 4 / 6 |
| aes RCON | detected | 1 / 1 |
| sha rotate | detected | 2 / 7 |
| pclmul imm halves | detected | 3 / 3 |
| cmp predicate imm[2:0] | detected | 2 / 6 |
| cmp feature ignores imm | detected | 2 / 6 |
| vcvtps2ph ignores MXCSR.RC | detected | 2 / 2 |
| vcvtps2ph directed rounding | detected | 2 / 2 |
| floor/ceil under FTZ | detected | 12 / 12 |
| f32 rounding via cvtps2dq | detected | 3 / 9 |
| half to float keeps sNaN | detected | 8 / 8 |
| float to half ignores DAZ | MISSED | 0 / 2 |
| half to float -0 under RC down | detected | 7 / 7 |
| fma no NaN fix-up | detected | 32 / 32 |
| fma NaN priority | detected | 24 / 32 |
| fma no fneg look-through | detected | 6 / 32 |
| fma default NaN sign | detected | 32 / 32 |
| fma round-to-odd fix-up | detected | 12 / 12 |
| fma TwoSum term | detected | 12 / 12 |
| fma odd step | detected | 12 / 12 |
| fma fast path midpoint | detected | 12 / 12 |
| fma fast path denormal | MISSED | 0 / 12 |
| permd half selector bit | detected | 2 / 2 |
| permd halves swapped | detected | 2 / 2 |

Why the three are missed: no operand is a compile-time constant, so the straight-line `pdep`/`pext` code for a
constant mask is never built; the `vcvtps2ph` DAZ mutation needs DAZ together with a directed rounding mode, and
the MXCSR modes do not combine them; the FMA fast-path denormal mutation needs a denormal result next to a
rounding boundary, which neither the random nor the directed operands reach (the hand-written FMA tests do).

Mutations of the feature rewrite, of diagnostics, of rule files and of the constant-time checker change no
result of a correct program; an output comparison cannot see them and they are not in the sample.

## Not verified

- **Masked macro intrinsics.** 848 `_mask`/`_maskz`/`_mask3` intrinsics that are macros have their mask in the
  catalogue as an immediate: the generator only ever passes constant masks, and for masks of 16 lanes and more only
  values up to 255, so the upper lanes are never selected. Their results and states are weaker than the rest.
  A constant mask of 0 also lets the compiler drop the operation, which is why some of the `crash` calls build.
- The values of the other programs that build although their state is `crash` were not compared (R1 and R5 are the
  hand checks).
- The `swarog-mutation` ctest was not run on this branch.
- C results exist for LLVM 18 only, Rust results for LLVM 23. LLVM 19 and 23 have catalogues and states; their generated tests run only as
  the fast subset of `swarog-x86`, against the LLVM 18 known list.
- **Half and bfloat without SSE2, and exact x87:** no rung of these tests is such a processor (`pentium-m-m32` has SSE2). They rest
  on the groups `badactor` (`badactor6_nosse2`) and `x87` of `run-tests.sh`.
- `oracle-unstable` rows (the two native builds disagree) are not passes: 56 rule-lowered intrinsics per rung.
- AMD forms (FMA4, XOP, TBM) have no reference: only that they build is seen. SSE4a was compared on an AMD EPYC.
- MXCSR exception flags; DAZ together with directed rounding; constant operands.
- Rust: names only.
- The results come from a plugin built from the branch point (3c55ea1). After a merge that changes a lowering
  (for example the constant-time shuffles), rebuild, regenerate the states and rerun the shuffle and permute
  intrinsics.

## Immediates

The `imms` of a catalogue are the values clang accepts with warnings off, which is not always the range of the
instruction: `_mm_round_ps` has 16, `_mm_cmp_ps` has 256 although 0..31 are meaningful. The variant numbers in
`tested-llvm<N>.json` index these lists.

## SSE3, SSSE3 and AVX intrinsics still refused on Pentium M and x86-64

Stage 5B lowered the SSE3, SSSE3 (MMX registers) and AVX intrinsics listed here by stage 5A
([stage5b-sse3avx.md](stage5b-sse3avx.md)). Left refused: `_mm_monitor` and `_mm_mwait`
(normally privileged, no user-space equivalent).

"Requires" is the feature clang asks for. Intrinsics of these instruction sets that clang writes as generic IR need
no rule and are not in the lists.

## Generic IR: differences that are not SWARog rules

On core2, intrinsics that clang writes as generic IR differ from the native instruction in these classes
(`"origin": "generic"` in `tested-llvm18.json`):

- add and multiply of packed floats (split 256 and 512-bit forms, and the masked forms): NaN payloads only;
- floating point reductions (`_mm512_reduce_add_ps` and similar): order of the operations, NaN payloads;
  `_mm*_reduce_min_ph` returns -infinity where native returns a NaN, for inputs that contain NaNs;
- unsigned 32 and 64-bit to float conversions under round-down: -0 for 0 (LLVM's expansion; same effect as R4).

## Regenerating

The states are those of an ordinary Linux program (since 2026-12-22): in freestanding code the operations of
SWARog Runtime (RDRAND, RDSEED, RDPID, RDTSCP) are refused.

```bash
python3 -I tools/x86matrix/xed_inventory.py --xed <clean XED checkout> -o matrix/x86/inventory.json
python3 -I tools/x86matrix/catalog.py --llvm 18 --work <dir> --xed64 $SDE/xed64 -o matrix/x86/intrinsics-llvm18.json
python3 -I tools/x86matrix/states.py --llvm 18 --plugin <so> --work <dir> -o matrix/x86/states-llvm18.json
```
