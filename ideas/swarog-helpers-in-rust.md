# Idea → decision: SWARog helpers written in Rust, shipped as LLVM bitcode

> Built since: the helper mechanism with a first helper (integer FMA) and the support matrix ([plugins/swarog/docs/helpers.md](../plugins/swarog/docs/helpers.md), [plugins/swarog/docs/support-matrix.md](../plugins/swarog/docs/support-matrix.md)).

Status: owner decisions 2026-12-18 (see `docs/roadmap.md`, which is binding).

## What

Hard lowerings (string compares `pcmpistr`/`pcmpestr`, gather/scatter,
AVX-512 masking, VNNI, large shuffles, approximations such as
`rcp28`/`rsqrt28`) are written as ordinary Rust functions in a `no_std`
helper library, tested like ordinary code, compiled to **LLVM bitcode** and
linked into the program's module by the SWARog pass, instead of being built
by hand in C++ through IRBuilder.

```
llvm.x86.<intrinsic>(...)            in the program's IR
   → thin IR shim (vector ↔ array)   built by the pass
   → call swarog_rs_<intrinsic>(...)  from the helper bitcode, linkonce_odr hidden
   → inlined and optimised, then compiled for the target CPU by the backend
```

## Why bitcode, not a binary

- The optimiser can inline the helper and optimise it with the caller.
- The backend compiles it for the actual target CPU (SSE2 for Pentium M class,
  AVX for Ivy Bridge), which a prebuilt object cannot do.
- No ABI problems with passing 256/512-bit vectors across an object boundary.
- The constant-time checker works on IR, so it also covers the Rust helpers.

## Decisions (owner, 2026-12-18)

1. **One helper build per LLVM major, with the Rust release whose LLVM is
   that major.** Bitcode is readable only by the same or a newer LLVM, so the
   helpers live in a directory per LLVM major (`plugins/swarog/helpers/llvm<N>/`
   build outputs; one shared Rust source), built with the newest stable Rust
   on that LLVM major (determined from `rustc -vV`, recorded with the
   toolchain's signature check in the build manifest). This is repetitive
   work, so it is driven by a **support matrix**:

   | intrinsic | rung(s) | LLVM 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 |
   |---|---|---|---|---|---|---|---|---|---|
   | `llvm.x86.sse42.pcmpistri128` | SSE2, SWAR | status per cell: `native` / `lowered` / `helper` / `refused` / `not in this LLVM` / `untested` |

   The matrix is generated (from the pass's classification listing per LLVM
   version plus the test results), committed, and checked by CI-style tests:
   every `helper` cell must have an equivalence test passing on that LLVM.
2. **Bit-exact like the processor, from Intel's documentation where it
   exists.** Helpers follow the SDM pseudocode exactly. Where Intel defines
   only a bound (for example the `rcp28` relative error below 2^-28), the
   helper follows the hardware's actual result as reproduced by Intel SDE on
   a chip that has the instruction (Knights Landing, `-knl`, for AVX-512ER),
   and the documentation gap is noted. Anything that cannot be made
   bit-exact stays a hard error or an explicit opt-in with a warning, as
   `aes-table` is today.
3. **Freestanding:** the helper library is `no_std`, no panics
   (`panic = "abort"`, no unwinding paths reachable), no allocation, no libc
   or compiler-rt calls, so `-m32 -ffreestanding` builds keep working. A test
   scans the linked helpers for external calls.

## Tests

- `cargo test` with property tests per helper against a scalar model.
- The existing SWARog harness: equivalence against native code under SDE on
  every rung and every supported LLVM major, mutation checks per helper,
  ISA scans of the final binaries, the constant-time checker for crypto.

## Open points

- Shim shape for vector arguments (arrays by pointer vs by value) per LLVM
  version; measured overhead after inlining.
- Where the helper bitcode lives at build time in Koval's guest images (one
  file per LLVM major next to the plugin).
