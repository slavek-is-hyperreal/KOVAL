# SWARog: automatic SIMD laddering (idea, 2026-12-17)

> Built since: stages 1 to 4 and the integration into Koval ([plugins/swarog/README.md](../plugins/swarog/README.md)); [docs/roadmap.md](../docs/roadmap.md) is the current plan.

Status: research idea from the owner. Not scheduled.

## Problem

Code that uses target-specific SIMD intrinsics (`_mm256_*`, `_mm512_*`,
`core::arch::x86_64::*`) without a fallback either fails to build for a
weaker CPU or crashes with an illegal instruction. Libraries with runtime
dispatch avoid this, but their fallback is often plain scalar code, even
where a better intermediate level exists.

## Idea: per-operation laddering

For each SIMD operation the build picks the best level that the target
CPU (from its KHP profile) can execute:

- x86: AVX-512 → AVX2 → SSE4.1/SSSE3 → SSE2 → SWAR64 → scalar
- ARM: SVE → NEON → ARMv6 SIMD → SWAR32 → scalar
- RISC-V: V → SWAR64 → scalar

The choice is made per operation, not for the whole program. Two
examples:

- `_mm256_cmpeq_epi8` on a Pentium M becomes 2× SSE2 `pcmpeqb`.
- `_mm256_mullo_epi32` there becomes an SSE2 emulation, because `pmulld`
  arrived only with SSE4.1.

Where several rungs are available, a micro-benchmark per rung decides. It
runs once per hardware profile, with the probe on the device, and the
result is cached. A lower rung sometimes wins, for example SWAR on short
data.

## Principle: mechanical translation, no rewriting by people or AI

SWARog never asks a person or a model to rewrite code. The target-specific
SIMD code that a project already contains (usually an `#if
defined(__AVX2__)` branch) is compiled for the weaker target by a
deterministic translation of each intrinsic. Correctness comes from
equivalence tests, not review: each translated intrinsic is compared with
the native instruction, on a machine that has it, over random and edge-case
inputs.

Two mechanical routes:

1. **Header level (C/C++), available today.** Compile the AVX2 branch
   although the target has no AVX2, with every `_mm256_*` intrinsic
   provided by a portable implementation (SIMD Everywhere style). For
   example, `_mm256_maddubs_epi16` becomes two SSSE3 `_mm_maddubs_epi16`.
   The work is in forcing the project's `__AVX2__` branch while forcing the
   intrinsics layer to emulate rather than emit native AVX2.
2. **Compiler level (LLVM), the target design.**
   - Generate IR with AVX2 enabled. Most AVX2 intrinsics are already generic
     vector IR there; only a few dozen remain as `llvm.x86.avx2.*`
     intrinsics.
   - A pass rewrites those into target-independent IR from a fixed
     semantics table.
   - Then normal codegen for the profile's CPU (e.g. `ivybridge`). LLVM's
     type legalization performs the ladder automatically: 256-bit integer
     ops are split into 2×128-bit SSE, and fall back to scalar without SSE.
   - The same mechanism covers C, C++ and Rust (`core::arch` intrinsics end
     up as the same IR). It fits Koval's shared LLVM layer.

Measured motivation (`archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md`): on Ivy Bridge both
the official llama.cpp and Koval's build run the portable
`ggml_vec_dot_tq2_0_q8_K_generic`, because the hand-written TQ2_0 kernel
exists only for AVX2/NEON. A mechanically translated AVX2 branch (SSSE3
`pmaddubsw`) would replace the generic code.

## Mechanisms

- **C/C++:** inject a portable intrinsics header. SIMD Everywhere
  (SIMDe) is prior art: `-include simde/x86/avx2.h
  -DSIMDE_ENABLE_NATIVE_ALIASES`. Choosing the rung would mean selecting
  or patching its implementations to match the profile and benchmarks.
- **Rust:** `core::arch` intrinsics are compiler builtins. Koval now
  vendors every dependency before the build, so a rewrite pass over
  `vendor/` can map `core::arch::x86_64::_mm256_*` to a `swarog` crate
  that offers the laddered implementations. Code written with portable
  SIMD (`std::simd`, `wide`) is already lowered by LLVM to SSE2 or scalar
  code, though not to SWAR. A SWAR-aware LLVM lowering is a research
  topic of its own.

## Where it fits in Koval

It would be a transformation plugin that runs between the fetch and
build phases.

- **Detection:** scan the code for intrinsics and `target_feature`.
- **Conformance:** disassemble the result and check that it contains no
  instruction outside the profile. This is the existing plan's
  compatibility test.

## Correctness

Every rung must be bit-identical to the native operation: saturation,
overflow and NaN propagation included. This needs property tests that
compare each rung against the native instruction on capable hardware.
OxiScript additionally requires identical results on every engine.

## Best first test target

The Eee PC (Pentium M: SSE2, no SSSE3/AVX) and an armv6 board without
NEON.

## Stage 2: SSE4.2 and SSE4.1 branch (2026-12-18)

Done on branch `swarog-stage2` (details and the lowering table:
`archive/2026-12-18-stage2-sse4/stage2-sse4.md`).

- **CRC32C:** `llvm.x86.sse42.crc32.{32.8,32.16,32.32,64.64}` become a
  table-driven CRC32C (Castagnoli, reflected 0x82F63B78). It is **not** the
  zlib CRC-32 (0xEDB88320); the `crc32` instruction has no pre/post
  inversion, so the lowering does none either.
- **String compare:** the whole `pcmpistri/m` and `pcmpestri/m` family plus the
  `a c o s z` flag forms, all 128 imm8 modes (ub/uw/sb/sw x equal-any/ranges/
  equal-each/equal-ordered x four polarities x index/mask select). No
  `_mm_cmpistr*` use was found in the local source trees (llama.cpp, SIMDe
  tests only), so the family was done in full instead of by subset.
- **SSE4.1:** the 16 intrinsics clang still emits as `llvm.x86.sse41.*`
  (blendv, dpps/dppd, insertps, mpsadbw, packusdw, phminposuw, ptest, round).
  The other smmintrin.h intrinsics are generic IR and only had to be tested.
- **Stage 1 gaps closed:** `rdtscp` (opt-in `rdtscp-lfence`, otherwise a
  hard error), tzcnt/`rep bsf` policy (finding in the docs), mitigation and
  mode features (`retpoline`, `harden-sls`, `lvi`, `soft-float`, negations such
  as `-sse`) survive the target rewrite, 19 dead table keys pruned and a test
  that catches new ones against `IntrinsicsX86.td`.
- **Evidence:** 2227 checks in the full matrix, 0 failures (1225 of them new
  stage 2 equivalence checks against `sde -nhm` as the oracle) on
  core2 (SDE Merom and native), x86-64 (SDE P4P) and pentium-m `-m32`; mutation
  checks (wrong CRC polynomial, broken pcmpstr aggregation, dropped `-sse`,
  dropped retpoline, dead table key) are detected.

Open for stage 3 (BMI): see the end of `archive/2026-12-18-stage2-sse4/stage2-sse4.md`.

## Stage 3: BMI branch (2026-12-18)

Done on branch `swarog-stage3` (details, the inventory and the lowering table:
`archive/2026-12-18-stage3-bmi/stage3-bmi.md`).

- **Inventory:** of the BMI1/BMI2/LZCNT/POPCNT/TBM/ADX/MOVBE/BSWAP/MULX
  intrinsics only 14 names stay `llvm.x86.*`: `bmi.bextr/bzhi/pdep/pext`
  (32/64), `tbm.bextri` (u32/u64), `addcarry`/`subborrow` (32/64). The rest
  (tzcnt, lzcnt, popcnt, andn, bls*, nine TBM ops, bswap, MOVBE, mulx) is
  generic IR that LLVM legalizes itself. `addcarry`/`subborrow` select as
  `adc`/`sbb` everywhere, so they need no entry.
- **Lowered (exact SDM semantics):** `bextr`, `bextri`, `bzhi`, `pdep`, `pext`.
  LLVM 18 has no `llvm.pdep/pext`: loop over the set mask bits (popcount
  iterations, not constant time), straight-line code per run of mask bits when
  the mask is a constant after inlining.
- **TBM:** Intel SDE does not decode TBM at all, so the oracle is a reference
  implementation from the AMD APM, anchored on published values and on the real
  BMI1 `bextr` (same field rule) on SDE Haswell.
- **tzcnt/lzcnt:** LLVM never emits `lzcnt` for a target without LZCNT (no
  `rep bsr` idiom), so unlike tzcnt there is no NOTE tier: a `lzcnt` there is
  hand-written and a finding. `scan-asm` had a blind spot (XED decodes F3 0F BD
  as BSR on those chips and passed it); fixed and tested.
- **Evidence:** see the test numbers in `archive/2026-12-18-stage3-bmi/stage3-bmi.md`'s commit and the
  final report; mutation checks (bextr length clamp, bzhi index >= width, pdep bit
  order, unrolled constant-mask shift, pext position) are detected.


## Stage 4: crypto branch (2026-12-18)

Done on branch `swarog-stage4` (details, inventory, design, evidence:
`archive/2026-12-18-stage4-crypto/stage4-crypto.md`).

- **Inventory:** of `wmmintrin.h`, `shaintrin.h`, `vaesintrin.h` and `vpclmulqdqintrin.h` exactly 23
  names stay `llvm.x86.*`: `aesni.aes{enc,enclast,dec,declast}` (128 / 256 / 512), `aesni.aesimc`,
  `aesni.aeskeygenassist`, `pclmulqdq` (128 / 256 / 512), `sha1{rnds4,nexte,msg1,msg2}`,
  `sha256{rnds2,msg1,msg2}`. All are in the lowering table.
- **AES:** the default lowering is constant time: all 16 bytes of the block are transposed into 8
  bit planes inside one 128-bit register and the Boyar-Peralta depth-16 S-box circuit (128 gates)
  runs on them; MixColumns is SWAR. No table, no branch. The old stage 1 behaviour
  ("aes-table: no implementation yet") is now a real opt-in: a table S-box, a warning per use,
  and the constant-time checker rejects it on purpose.
- **PCLMULQDQ:** fixed 64-iteration mask loop (LLVM 18 has no generic clmul; trunk does).
  VAES / VPCLMULQDQ 256 / 512 are 2x / 4x of the 128-bit lowering.
- **SHA-1 / SHA-256:** the SDM pseudocode as plain arithmetic, constant time by construction.
- **Constant-time evidence:** a taint-walking checker over all helpers (static, after lowering and
  after the O2 pipeline), tested on bad code (table AES, branchy clmul), plus a machine-code check
  (no conditional jump, no indexed memory operand in the final AES / SHA helpers).
- **Found on the way:** LLVM 18's CPU tables omit `aes` for Westmere ... Broadwell and Silvermont, so
  `-mcpu=ivybridge` would have lowered AES-NI the CPU executes; `makeTarget` now adds it for those
  CPUs.
- **Evidence:** numbers of the final matrix, the known-answer vectors (FIPS-197, NIST SHA-1 and
  SHA-256 examples, GCM test case 2) and the mutation checks are in the stage 4 doc and in the
  final report.

## Roadmap (agreed with the owner, 2026-12-18)

Order towards Koval integration (LLVM 19 and 23 first, then C/C++, then Rust, then the rest) is set in `docs/roadmap.md`, which is binding.

A long-running hobby project, spread over months. Quality over speed.

1. ~~Finish stage 4 (crypto: PCLMUL, constant-time AES, SHA).~~ Done, see above.
2. **Split the pass into per-family modules** (`lib/families/<family>.cpp` with
   one registration table, plus per-family test files), so that several
   contributors or agents can work in parallel without conflicts. At the
   same time, **port to LLVM 16–23**: one source, version guards, one plugin
   build per LLVM major, and the full test matrix per version.
3. **Work list from the official documentation** (`plugins/swarog/tools/doccheck/`):
   the Intel Intrinsics Guide, the SDM and the AMD APM. The repo cites these
   documents but never stores them.
4. **Work packages** cut by family and operation, sized by weight:
   - simple (saturating arithmetic, compares, min/max, logic): ~25 per package;
   - medium (pack/unpack, in-lane shuffles, variable shifts, conversions):
     ~10–15 per package;
   - hard (`pcmpistr`, cross-lane permutes, gather/scatter, AVX-512 masking
     with zeroing, VNNI, AES): 2–5 per package.
   
   Definition of done for each package:
   - semantics cited from the SDM/APM;
   - edge cases listed explicitly;
   - SDE-oracle equivalence on every rung (ivybridge, core2, x86-64,
     pentium-m) and every LLVM version;
   - at least one mutation check;
   - clean ISA scans.
   
   At most 2 packages run in parallel on the shared 4-core machine.
5. **Priority:** what llama.cpp, ggml and bitnet.cpp use first, then the
   rest of AVX2, then the core AVX-512 families.
6. **Acceptance test:** Microsoft's bitnet.cpp (BitNet b1.58 2B-4T, I2_S) on
   an Ivy Bridge, built through SWARog. The `--temp 0` output must match the
   native AVX2 build run under SDE, and its speed is measured under the
   measurement lock.

See also [swarog-doctor.md](swarog-doctor.md): an idea for a `swarog doctor` CLI (ISA detection, source location and rewrite advice as JSON, for people and AI agents).
