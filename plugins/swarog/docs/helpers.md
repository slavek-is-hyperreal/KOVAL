# Bitcode helpers

Hard lowerings can be ordinary Rust functions (`plugins/swarog/helpers`, `no_std`) instead of IR
built by hand in C++. The plugin build compiles them to LLVM bitcode and embeds it; the pass
links a helper into the program when the lowering of a rule uses it. The reasons for bitcode
and the owner's decisions are in [ideas/swarog-helpers-in-rust.md](../../../ideas/swarog-helpers-in-rust.md).

| Helper | Used for |
|---|---|
| `fma_f64`, `fma_f32` | Exact fused multiply-add in integers: `double`, and `float` on targets without SSE2 (or with `SWAROG_FMA_IMPL=int`). Until 2026-12-19 these were C++ (`fmaSoftHelper`). |
| `fma_rc_f64`, `fma_rc_f32` | Fused multiply-add in integers with a given rounding mode, DAZ and FTZ: the AVX-512 forms with embedded rounding (`lib/lower/mem512.inc`). |
| `clmul_ct64`, `clmul_ct32` | Carry-less multiply (`pclmulqdq`) without PCLMUL, 64-bit and 32-bit targets, constant time ([fast-lowerings.md](fast-lowerings.md#4-pclmulqdq-without-pclmul-integer-multiplies)). Inlined into the checked crypto helper `swarog.clmul64`. |
| `half_from_f32`, `half_from_f64`, `half_from_f80`, `half_from_i64`, `half_from_u64`, `half_to_f32`, `half_add`, `half_sub`, `half_mul`, `half_div`, `half_sqrt`, `half_frem`, `half_fma`, `half_round` | Exact IEEE 754 binary16 conversions and operations in pure integers (single rounding, ties to even) on targets without SSE2 (`lib/lower/half_nosse2.inc`, `helpers/src/half.rs`). |
| `bf16_from_f32`, `bf16_from_f64`, `bf16_from_f80` | Exact bfloat16 conversions in pure integers (single rounding, ties to even, denormals preserved) on targets without SSE2 (`lib/lower/half_nosse2.inc`, `helpers/src/bf16.rs`). |

## How it works

1. A rule names the helpers its function may use:
   `"replace": { "function": "lowerFmaGeneric", "helpers": ["fma_f32", "fma_f64"] }`.
   The C++ function stays the shim: it splits vectors, applies the NaN rules and calls the helper.
2. `tools/automagicon/helpers.py` runs `rustc --emit=llvm-bc` on `helpers/src/lib.rs` (opt-level 1,
   no vectorization: the program's own pipeline optimizes for the program's CPU) and writes the
   bitcode as a C++ array.
3. `bitcodeHelper()` in `SWARogLower.cpp` parses it on first use and moves the one function into the
   module as `swarog.fma.f64`: internal, inlinable, without any attribute of the Rust build. The
   function then gets the CPU and features of the target like every other function, so it cannot
   carry a feature above the rung. (The no-SSE2 half and bfloat helpers are linked by
   `linkBitcodeHelper()`, which `bitcodeHelper()` shares.)

The pass stops the build if a lowering asks for a helper that its rule does not name, if a helper
calls anything except LLVM's target-independent intrinsics (so no panic, allocation, libc or
`core::arch`), or if the bitcode has a global variable (a lookup table would need the data layout
of the target; not needed yet).

Helpers are scalar code without memory access. Such IR does not depend on the data layout, so one
bitcode file compiled for x86-64 also serves 32-bit programs.

Measured for the FMA helpers against the C++ ones they replaced (dot product, 4096 elements, lowered
for Ivy Bridge and run on one, median of 7, same result bits; `float` with `SWAROG_FMA_IMPL=int`):

| LLVM | Type | Instructions in the helper, C++ → Rust | ns per multiply-add, C++ → Rust |
|---|---|---|---|
| 18 | `double` | 301 → 304 | 41.6 → 40.7 |
| 18 | `float` | 303 → 300 | 44.4 → 38.4 |
| 19 | `double` | 300 → 297 | 41.1 → 38.4 |
| 19 | `float` | 304 → 292 | 42.1 → 36.3 |
| 23 | `double` | 298 → 289 | 39.5 → 39.0 |
| 23 | `float` | 292 → 282 | 39.6 → 36.9 |

## Which rustc

LLVM reads bitcode of its own major and of older majors, not of newer ones (LLVM 18 and 19 refuse
bitcode of LLVM 23: "Unknown attribute kind"). Within a major the patch release does not matter:
LLVM 18.1.3 reads the bitcode of rustc's 18.1.7. The build takes `-DSWAROG_HELPER_RUSTC=<rustc>`
(default: `rustc` in `PATH`), refuses a rustc with a newer LLVM, and warns about an older one,
because the decision is one Rust release per LLVM major:

| LLVM | Rust release | Where it is from |
|---|---|---|
| 18 | 1.81.0 (LLVM 18.1.7) | rustup; the last release on 18 |
| 19 | 1.86.0 (LLVM 19.1.7) | rustup; the last release on 19. Debian 13 `rustc` (1.85.1) uses the same `libllvm19` as Debian's clang 19 |
| 23 | 1.101.0 (LLVM 23.1.8) | rustup; the rustc of the Rust guest image and the CI |

In the guest images: the C/C++ image build installs Debian's `rustc` for the plugin build and purges
it afterwards, which is simpler than passing in precompiled bitcode with a checksum (a second
artifact to build, pin and keep in step with the source), and the bitcode comes from the plugin's own
`libllvm19`. The Rust image uses its own rustc. Both record it as `helper_compiler` in
`/etc/koval/swarog.json`.

## Adding a helper

1. Write `#[no_mangle] pub extern "C" fn swarog_<name>` in `helpers/src`, with tests against an
   independent model (`cargo test -p koval-swarog-helpers`).
2. Name it in the rule and call `bitcodeHelper(X, "<name>")` in the rule's function.
3. The oracle tests of the rule prove it against the hardware. Add a mutation to
   `test/run-mutation.sh` (`build_mutant` with a changed helper source).

| Check | Where |
|---|---|
| Every helper that a rule names exists, every helper is named by a rule | `ctest -R swarog-rules` |
| The helpers as Rust code against libm's exact `fma` | `ctest -R swarog-helpers-rust`, `cargo test` |
| The linked function: internal, attributes of the target only, no undefined symbol in freestanding 64 and 32-bit objects, linked only when used | `ctest -R 'swarog-helpers$'` |
| Bit-exact against the native instruction on every rung | the rule's oracle (`fp`) |
| The tests notice a wrong helper, kept target features, an external call, a helper the rule does not name | mutations 27, 34 and 35 |
