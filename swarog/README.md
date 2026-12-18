# SWARog

SWARog is a deterministic LLVM pass that lowers x86 SIMD intrinsics to code a weaker CPU can execute, one operation at a time, with no rewriting of source code by people or by AI. It lives in the Koval repository and is meant as a build-time tool that Koval can apply for targets below a project's instruction set. **Wiring it into Koval's build pipeline is planned, not done**; today SWARog is used on its own, by hand or from a build script.

Status: stages 1 to 4 are done for x86 and verified against Intel SDE (see [Stages](#stages)). It is a long-running side project, built for correctness first; coverage grows by instruction family (see [Roadmap](#roadmap)).

## The problem

Code written with SIMD intrinsics (`_mm256_*`, `_mm512_*`, `core::arch::x86_64::*`) and no fallback either does not build for a weaker CPU, or builds and dies with an illegal instruction (SIGILL). Libraries with runtime dispatch avoid that, but their fallback is often plain scalar code even where a good intermediate level exists. Example: llama.cpp's hand-written kernels exist only for AVX2 and NEON, so on an Ivy Bridge (AVX, no AVX2) the portable scalar-ish path runs instead (see [docs/results-llama-cpp-2026-12.md](../docs/results-llama-cpp-2026-12.md)).

## The idea

Compile the project's existing AVX2 (or other) branch for the weaker target, and replace each target-specific intrinsic that the target cannot execute with an equivalent, target-independent LLVM IR sequence taken from a fixed semantics table. LLVM's own legalization then picks the best instruction available per operation. This is the SIMD ladder:

```
AVX-512 -> AVX2 -> AVX -> SSE4.x -> SSSE3 -> SSE2 -> SWAR -> scalar
```

Rules of the game:

- **Per operation, not per program.** For example a 256-bit integer compare on a Pentium M becomes two 128-bit SSE2 compares.
- **Native where the target has the feature.** An intrinsic whose feature the target supports is left alone (unless `SWAROG_LOWER_ALL` forces the software path, which the tests use).
- **Mechanical.** No heuristics and no rewriting by a person or a model. Correctness comes from equivalence tests, not review: each lowering is compared bit for bit with the native instruction.
- **Hard errors where semantics cannot be kept.** An x86 intrinsic whose feature the target lacks, and that has no table entry, is a hard error naming the user's call site, never silently kept. Examples: `RDRAND` (a software PRNG would change the security guarantees), Key Locker.
- **Explicit opt-ins where an approximation is the only option**, each with a warning per use: `rtm-abort` (no transaction ever starts, the fallback path is always taken), `clflush-nop` (CLFLUSHOPT/CLWB become CLFLUSH or a no-op, persistence ordering is lost), `rdtscp-lfence` (`lfence; rdtsc`, processor id 0), `aes-table` (table-based AES, not constant time).
- **Constant-time policy for crypto.** AES-NI is lowered by default to a constant-time bit-sliced implementation; the table version needs the opt-in, and the constant-time checker rejects it on purpose.

## How it works

SWARog is an LLVM 18 new-pass-manager plugin, `SWARogLower` (`swarog/lib/SWARogLower.cpp`, pass name `swarog-lower`).

```bash
# C / C++: as a clang pass plugin
SWAROG_TARGET_CPU=ivybridge clang-18 -O2 -mavx2 -fpass-plugin=SWARogLower.so -c kernel.c

# On IR or bitcode
opt-18 -load-pass-plugin=SWARogLower.so -passes=swarog-lower \
       -swarog-target-cpu=ivybridge in.ll -S -o out.ll

# Rust: stable rustc cannot load pass plugins, so go through bitcode
rustc --emit=llvm-bc -C opt-level=2 ...   # Rust's LLVM major must equal the plugin's
opt-18 -load-pass-plugin=SWARogLower.so -passes=swarog-lower in.bc -o lowered.bc
llc-18 -mcpu=ivybridge lowered.bc
```

Configuration (environment variables; each also has a command-line option for `opt`):

| Variable | Option | Meaning |
|---|---|---|
| `SWAROG_TARGET_CPU` | `-swarog-target-cpu` | CPU to lower to (default `x86-64`) |
| `SWAROG_TARGET_FEATURES` | `-swarog-target-features` | Explicit `+a,+b,-c` list on top of the CPU; the function attributes become exactly this set |
| `SWAROG_ALLOW` | `-swarog-allow` | Comma-separated opt-ins: `rtm-abort`, `clflush-nop`, `rdtscp-lfence`, `aes-table` |
| `SWAROG_LOWER_ALL` | `-swarog-lower-all` | Lower every table intrinsic even if the target has the feature (test aid) |
| `SWAROG_GENERIC_ONLY` | `-swarog-generic-only` | Never emit native 128-bit SSSE3 intrinsics; generic IR only |
| `SWAROG_CT_CHECK` | `-swarog-ct-check` | Run the constant-time checker over the crypto helpers; a violation aborts the build |

`-swarog-verbose` prints each lowered intrinsic, `-swarog-list-classes` and `-swarog-list-table` print the classification and the lowering table.

**Exact target-feature rewrite.** Clang puts `target-cpu` and `target-features` on every function, and the backend would otherwise be free to select instructions the target lacks. SWARog rewrites both on each function to: the function's ISA features that the target has, plus the function's mode features (`retpoline`, `harden-sls`, `lvi-*`, `soft-float`, `prefer-*`), plus the function's negations (`-sse`, ...), with `target-cpu` set to the target. An ISA feature the target lacks is never kept or added, and a negation is never dropped, so a function built with `-mno-sse` never gets a lowering that needs SSE. The feature set of the target comes from LLVM's own subtarget tables (with a correction for AES-NI, which LLVM 18 omits for Westmere through Broadwell and Silvermont).

**Classification.** Every `llvm.x86.*` intrinsic is classified in one data-driven table as native-only (needs the feature), hard error, opt-in, or lowered (has a semantics-table entry). The doc cross-check ([swarog/docs/doccheck-report.md](docs/doccheck-report.md)) counts 7126 intrinsics in Intel's Intrinsics Guide, of which 2737 reach a named `llvm.x86.*` intrinsic (the other 4389 are generic IR, which LLVM legalizes by itself, or not LLVM at all), and 150 lowering-table entries. That is the real scale of the work: most of AVX2 is already generic IR in clang and only needs testing; the remainder needs a table entry.

## Verification

Nothing is accepted on reading the manual alone:

- **Equivalence against native code, on every rung.** Test programs call each intrinsic on random and edge-case inputs and print a hash. The oracle is the same program compiled natively for a CPU that has the feature and run under **Intel SDE** (`-hsw`, `-nhm`, `-wsm`, `-glm`, `-icl`, ...). The lowered code is built for each rung (Merom/core2, x86-64 baseline, Ivy Bridge, Pentium M in 32-bit mode, plus a "lower everything on Haswell" rung), at `-O2` and `-O0`, run under the matching SDE chip and natively where possible, and must print the same hash. TBM is the exception: SDE does not emulate it, so the oracle is a reference implementation written from the AMD manual and anchored to published values and to the real BMI1 `bextr`.
- **ISA scans.** `tools/check-isa.sh` (objdump based) and `tools/scan-asm.sh` / `scan-asm.py` (Intel XED against a target chip) check every lowered binary for instructions the target lacks; a source mode finds hand-written inline asm, `.S` files, perlasm and Rust `asm!` that the IR pass cannot see. Known blind spots (for example `rep bsf` printed as `tzcnt`) are documented and tested.
- **Mutation tests.** `test/run-mutation.sh` deliberately breaks the pass (wrong CRC polynomial, broken `pcmpstr` aggregation, dropped `-sse`, `bextr` length off by one, `bzhi` index, `pdep` bit order, S-box bit flip, ShiftRows direction, wrong SHA rotate, swapped `pclmul` halves, a branching clmul, ...) and requires the tests to notice, each with a control that passes.
- **Constant-time checker** (`-swarog-ct-check`) for the crypto helpers: a taint walk that rejects secret-dependent branches, selects, addresses, shift amounts and divisions, run after lowering and after the full `O2` pipeline, plus a machine-code check of the final AES and SHA helpers (no conditional jump, no indexed memory operand). It is tested on bad code. It does not claim per-microarchitecture timing proofs.
- **Documentation cross-check** (`tools/doccheck/`): joins Intel's Intrinsics Guide with clang 18 and the pass's table, and parses the feature rules. Documents are downloaded at run time and never stored (see [References](#references)).

Latest recorded numbers: stage 3 matrix 2977 checks, 0 failures; stage 4 `ctest` 13 of 13 test groups pass with SDE (crypto group 772 checks, `ct` group 52), mutation checks all detected.

## Stages

| Stage | Covers | Document |
|---|---|---|
| 1 | AVX2 and AVX lowering to generic IR (including the SSSE3 rung, which splits 256-bit ops into native 128-bit), exact target-feature rewrite, intrinsic classification table, opt-ins, `scan-asm`, the test harness | [ideas/swarog.md](../ideas/swarog.md), [inventory-ggml-x86.md](docs/inventory-ggml-x86.md) |
| 2 | SSE4.2 and SSE4.1: CRC32C (not zlib CRC-32), the whole `pcmpistr/pcmpestr` family (all 128 imm8 modes), `blendv`, `dpps`, `insertps`, `mpsadbw`, `phminposuw`, `ptest`, `round` (MXCSR-honouring), `rdtscp` opt-in, mode-feature preservation, tzcnt policy | [stage2-sse4.md](docs/stage2-sse4.md) |
| 3 | BMI1/BMI2/TBM: `bextr`, `bextri`, `bzhi`, `pdep`, `pext` (loop, or straight-line code for constant masks), inventory of LZCNT/POPCNT/ADX/MOVBE/MULX (generic IR), tzcnt/lzcnt policy | [stage3-bmi.md](docs/stage3-bmi.md) |
| 4 | Crypto: AES-NI (constant-time bit-sliced default, opt-in table), PCLMULQDQ, SHA-1/SHA-256, VAES, VPCLMULQDQ; constant-time checker; known-answer tests (FIPS-197, NIST SHA examples, GCM) | [stage4-crypto.md](docs/stage4-crypto.md) |
| 5 (next) | Lower SIMD rungs for the Pentium M, and an AVX-512 subset | not started |

Measured on the ggml AVX2 kernels (`quants.c`, [inventory](docs/inventory-ggml-x86.md)): lowered for Ivy Bridge the object has 7909 instructions with 0 outside the target ISA, against 4032 native AVX2 instructions of which 953 an Ivy Bridge cannot execute. Code size and speed cost are real; the point is correct code on the target, not parity with native.

## The Rust intrinsic matrix

`rust-matrix/` runs every `core::arch::x86_64` / `x86` intrinsic of a Rust toolchain through the pass and reports, per intrinsic and per target CPU, whether it lowered, ran and matched a native oracle ([README](rust-matrix/README.md), [RESULTS](rust-matrix/RESULTS.md)). Results below are for LLVM 18 (Rust 1.81.0), run at the stage 3 tip, **before** the stage 4 crypto lowerings, so the AES, SHA and PCLMUL rows there are out of date.

| status | core2 | x86-64 | ivybridge | haswell | pentium-m |
|---|---|---|---|---|---|
| OK (lowered, equals oracle) | 2473 | 2495 | 2287 | 2103 | 2465 |
| NATIVE (target has it, equals oracle) | 350 | 323 | 610 | 861 | 306 |
| UNSUPPORTED (no lowering yet) | 1463 | 1468 | 1388 | 1356 | 1442 |
| HARDERR (refused by policy) | 24 | 24 | 20 | 20 | 22 |
| MISMATCH | 38 | 38 | 37 | 2 | 30 |
| LLC-ERROR | 162 | 162 | 164 | 164 | 162 |

Caveat: each intrinsic is run on only **three input sets** (random, edge values, random bits) with fixed immediates; "no mismatch" means "equal on those inputs", not a proof. 53 to 65 intrinsics per architecture were skipped (undefined results, machine state, privileged, Key Locker, AMX, `_xend`, the `bt` family). No lowered binary contained an out-of-target instruction, and no SIGILL or crash cell appeared. The 162 `LLC-ERROR` cells are AVX-512 intrinsics that Rust 1.81 implements with inline `asm!`, which an IR pass cannot see; newer stdarch uses generic IR for most of them, so a run on an LLVM 23 toolchain should look different.

## Known limitations and known bugs

Limitations:

- x86 only. The AVX-512 ladder is partial: of the AVX-512F intrinsics, about half are lowered or native on the lower rungs and about 1000 are still unsupported (see the matrix).
- Lowerings cost instructions and speed (for example a software AES round is about 250 to 440 instructions; a `pclmulqdq` is a 64-iteration loop; `pdep`/`pext` with a runtime mask loop over the set bits and are not constant time).
- Exception flags are not reproduced in general; NaN payloads are outside the exactness claim of some float lowerings (`dpps`).
- The IR pass cannot see inline assembly; use `scan-asm src`.
- The pass currently targets LLVM 18 only.

Bugs found by the matrix and the doc cross-check, being fixed (the first four are silent or loud correctness problems in lowerings, listed here so users know):

1. **`_mm_cmp_ps/pd/sd` predicates 8..15 and 24..31 are wrong without AVX** (core2, x86-64, pentium-m): the ordered/unordered and signalling bits of the immediate are lost, silently producing wrong results.
2. **FMA lowering differs from hardware for NaN inputs:** the lowering goes through `llvm.fma` and libm `fmaf`; when more than one operand is a NaN the returned payload differs from `vfmadd` (non-NaN inputs match).
3. **VPCLMULQDQ 256/512 on Ivy Bridge:** the pass let them through and `llc` aborted; a clean diagnostic is expected (the stage 4 lowering of VPCLMULQDQ is meant to cover this; the matrix predates it and has not been re-run).
4. **Fatal errors abort the whole module** for some immediates (`vcvtps2ph` with a non-zero rounding immediate, `mpsadbw`, non-constant gather scale) instead of listing the offending functions.
5. **Weak AVX-512 feature rules:** the classification maps the whole `avx512` prefix to `avx512f`; of 399 reachable names, 246 need more (AVX512VL, BW, DQ, CD, VBMI, VNNI, IFMA). On a target with AVX512F but without those, the table says "native, keep" and the backend fails or the code traps. The `aesni.*.256/.512`, `pclmulqdq.256/.512`, `vgf2p8*`, `avx512bf16` and `mmx.*` rules are similarly too weak. The fix is to classify by suffix and by the Intel CPUID flags.
6. `_mm512_reduce_add_ps` / `_mm512_reduce_mul_ps` differ from native on Haswell by reduction order (probably expected FP reassociation).

Full lists: [rust-matrix/RESULTS.md](rust-matrix/RESULTS.md) and [docs/doccheck-report.md](docs/doccheck-report.md).

## Roadmap

A long-running hobby project spread over months; quality over speed.

1. Stage 4 crypto (done).
2. **Split the pass into per-family modules** (`lib/families/<family>.cpp` with one registration table, plus per-family test files) so that several contributors or agents can work in parallel. At the same time **port to LLVM 16 to 23**: one source with version guards, one plugin build per LLVM major, and the full test matrix per version.
3. **Work list from the official documentation** (`tools/doccheck/`): the Intel Intrinsics Guide, the SDM and the AMD APM.
4. **Doc-driven work packages** cut by family and operation, sized by weight: simple (saturating arithmetic, compares, min/max, logic) about 25 per package; medium (pack/unpack, in-lane shuffles, variable shifts, conversions) 10 to 15; hard (`pcmpistr`, cross-lane permutes, gather/scatter, AVX-512 masking with zeroing, VNNI, AES) 2 to 5. A package is done when the semantics are cited from the SDM/APM, edge cases are listed, SDE-oracle equivalence holds on every rung and every LLVM version, there is at least one mutation check, and ISA scans are clean.
5. **Priority:** what llama.cpp, ggml and bitnet.cpp use first, then the rest of AVX2, then the core AVX-512 families. Stage 5 adds the lower SIMD rungs for the Pentium M and an AVX-512 subset.
6. **Acceptance test:** Microsoft's bitnet.cpp (BitNet b1.58 2B-4T, I2_S) built through SWARog on an Ivy Bridge; its `--temp 0` output must match the native AVX2 build run under SDE, and its speed is measured on a quiet machine.
7. **Later:** other architectures (ARM NEON/SVE, RISC-V V) as in the original idea, and Koval integration (detect intrinsics in a project, apply SWARog between the fetch and build phases, check the result with the ISA scanners).

## Build and test

Requirements: LLVM 18 development packages (`opt-18`, `llc-18`, `clang-18`, `llvm-18-dev`), CMake 3.16 or newer, a C++17 compiler, Python 3, `objdump`. Optional: Intel SDE (download it yourself; it is not stored here) for the oracle tests.

```bash
cd swarog
cmake -S . -B build -DLLVM_DIR=/usr/lib/llvm-18/lib/cmake/llvm -DSDE=$SDE_DIR/sde64
cmake --build build
ctest --test-dir build --output-on-failure
```

Without `-DSDE` (or `SDE` in the environment) the SDE-dependent parts are skipped and the rest runs. Test groups: `equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct`, plus the mutation run. To run one group directly:

```bash
PLUGIN=build/SWARogLower.so SDE=$SDE_DIR/sde64 GROUPS_RUN="sse4" swarog/test/run-tests.sh
```

Environment used by the tools: `PLUGIN` (path to `SWARogLower.so`), `SDE`, `WORK` (scratch directory), `CLANG`, `SWAROG_XED_DIR` (a clone of Intel XED for `scan-asm`), `SWAROG_DOC_CACHE` (download directory for `doccheck`). Several steps are CPU-heavy; do not run them on a busy shared machine. The Rust matrix needs a private rustup home with a Rust whose LLVM major equals the plugin's; see [rust-matrix/README.md](rust-matrix/README.md).

## References

The repository **cites** Intel and AMD documents and never stores them (no PDFs, no XML, no copied pseudocode). They are downloaded at run time by `tools/doccheck/doccheck.py`, which prints their hashes. Sources, revisions and the citation index are in [docs/references.md](docs/references.md): the Intel SDM, the Intel Intrinsics Guide data, the AMD64 APM, Intel XED, and LLVM 18's `IntrinsicsX86.td` and clang headers.

The Boyar-Peralta depth-16 AES S-box circuit used for constant-time AES is from J. Boyar and R. Peralta, *A Small Depth-16 Circuit for the AES S-Box* (IFIP SEC 2012); the gate list was written out from the paper, not copied from licensed code (details in [stage4-crypto.md](docs/stage4-crypto.md)).

## License

MIT, as the rest of the repository.
