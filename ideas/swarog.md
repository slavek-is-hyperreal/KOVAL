# SWARog: automatic SIMD laddering (idea, 2026-12-17)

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
