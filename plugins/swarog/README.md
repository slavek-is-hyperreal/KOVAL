# SWARog

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/img/swarog-dark.svg">
  <img alt="SWARog: a hammer splits one wide bar into four small blocks" src="../../docs/img/swarog-light.svg" width="360">
</picture>

SWARog is a deterministic LLVM pass that lowers x86 SIMD intrinsics to code a weaker CPU can execute, one operation at a time, with no rewriting of source code by people or by AI. It lives in the Koval repository and is a build-time tool that Koval applies for targets below a project's instruction set. **C/C++ builds** go through it (`[swarog]` in `koval.toml`, [docs/koval-integration.md](docs/koval-integration.md)): the C/C++ guest image carries the plugin, and the server checks the returned binaries against the target CPU and rebuilds with SWARog when they do not fit. **Rust builds** go through the same check, with the plugin loaded into rustc for target crates. Elsewhere SWARog is used on its own, by hand or from a build script.

Status: stages 1 to 5C and Runtime R6 (AMX) are done for x86 and verified against Intel SDE (see [Stages](#stages)); most of AVX10.2 and a few smaller sets are still refused. It is a long-running side project, built for correctness first; coverage grows by instruction family (see [Roadmap](#roadmap)).

## The problem

Code written with SIMD intrinsics (`_mm256_*`, `_mm512_*`, `core::arch::x86_64::*`) and no fallback either does not build for a weaker CPU, or builds and dies with an illegal instruction (SIGILL). Libraries with runtime dispatch avoid that, but their fallback is often plain scalar code even where a good intermediate level exists. Example: llama.cpp's hand-written kernels exist only for AVX2 and NEON, so on an Ivy Bridge (AVX, no AVX2) the portable scalar-ish path runs instead (see [docs/results-llama-cpp-2026-12.md](../../archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md)).

## The idea

Compile the project's existing AVX2 (or other) branch for the weaker target, and replace each target-specific intrinsic that the target cannot execute with an equivalent, target-independent LLVM IR sequence named by a fixed set of rules ([docs/rules.md](docs/rules.md)). LLVM's own legalization then picks the best instruction available per operation. This is the SIMD ladder:

```
AVX-512 -> AVX2 -> AVX -> SSE4.x -> SSSE3 -> SSE2 -> SWAR -> scalar
```

Rules of the game:

- **Per operation, not per program.** For example a 256-bit integer compare on a Pentium M becomes two 128-bit SSE2 compares.
- **Native where the target has the feature.** An intrinsic whose feature the target supports is left alone (unless `SWAROG_LOWER_ALL` forces the software path, which the tests use).
- **Mechanical.** No heuristics and no rewriting by a person or a model. Correctness comes from equivalence tests, not review: each lowering is compared bit for bit with the native instruction.
- **Hard errors where semantics cannot be kept.** An x86 intrinsic whose feature the target lacks, and for which no rule has a lowering, is a hard error naming the user's call site, never silently kept. Examples: memory protection keys (`RDPKRU`), Key Locker. Random numbers and the processor number come from the operating system ([SWARog Runtime](docs/runtime.md)).
- **Explicit opt-ins where an approximation is the only option**, each with a warning per use: `rtm-abort` (no transaction ever starts, the fallback path is always taken), `clflush-nop` (CLFLUSHOPT/CLWB become CLFLUSH or a no-op, persistence ordering is lost), `rdtscp-lfence` (`lfence; rdtsc`, processor id 0, no system call), `rdseed-getrandom` (RDSEED returns output of the kernel's generator), `aes-table` (table-based AES, not constant time), `fma-unfused` (FMA as a multiply and an add: two roundings, results differ from FMA hardware).
- **Constant-time policy for crypto.** AES-NI is lowered by default to a constant-time bit-sliced implementation; the table version needs the opt-in, and the constant-time checker rejects it on purpose.

## How it works

SWARog is an LLVM new-pass-manager plugin, `SWARogLower` (`plugins/swarog/lib/SWARogLower.cpp`, pass name `swarog-lower`), built once per LLVM major from one source: `SWARogLower-llvm<major>.so`. What it does with every intrinsic on every test CPU and LLVM major, and what is tested, is in the generated [support matrix](docs/support-matrix.md). Faster lowerings and their measurements: [docs/fast-lowerings.md](docs/fast-lowerings.md). Runs on real old CPUs: [docs/real-hardware.md](docs/real-hardware.md). Tested on LLVM 18, 19 and 23 (see [Build and test](#build-and-test) and [docs/llvm-versions.md](docs/llvm-versions.md)). A plugin only loads into clang/opt of the major it was built for.

```bash
# C / C++: as a clang pass plugin (here LLVM 18 from the Debian/Ubuntu packages)
SWAROG_TARGET_CPU=ivybridge clang-18 -O2 -mavx2 -fpass-plugin=SWARogLower-llvm18.so -c kernel.c

# On IR or bitcode
opt-18 -load-pass-plugin=SWARogLower-llvm18.so -passes=swarog-lower \
       -swarog-target-cpu=ivybridge in.ll -S -o out.ll

# Rust: stable rustc cannot load pass plugins, so go through bitcode
rustc --emit=llvm-bc -C opt-level=2 ...   # Rust's LLVM major must equal the plugin's
opt-18 -load-pass-plugin=SWARogLower-llvm18.so -passes=swarog-lower in.bc -o lowered.bc
llc-18 -mcpu=ivybridge lowered.bc
```

With another LLVM, use its `bin/clang`, `bin/opt`, `bin/llc` and `SWARogLower-llvm<major>.so`.

Configuration (environment variables; each also has a command-line option for `opt`):

| Variable | Option | Meaning |
|---|---|---|
| `SWAROG_TARGET_CPU` | `-swarog-target-cpu` | CPU to lower to (default `x86-64`) |
| `SWAROG_TARGET_FEATURES` | `-swarog-target-features` | Explicit `+a,+b,-c` list on top of the CPU; the function attributes become exactly this set |
| `SWAROG_ALLOW` | `-swarog-allow` | Comma-separated opt-ins: `rtm-abort`, `clflush-nop`, `rdtscp-lfence`, `rdseed-getrandom`, `aes-table`, `fma-unfused` |
| `SWAROG_FMA_IMPL` | `-swarog-fma-impl` | Exact f32 FMA implementation: `odd` (round to odd in double), `int` (integer helper) or `odd-always` (as the default, without its fast path); default `odd` where the function's target has SSE2, else `int`. All give the same bits under round to nearest; with another MXCSR.RC `int` still rounds to nearest even; test and benchmark aid |
| `SWAROG_X87` | `-swarog-x87` | Floating-point arithmetic on 32-bit targets without SSE (`float`) or SSE2 (`double`): `fast` (default: keep 80-bit x87 intermediates and warn once per module) or `exact` (round every computed `float` through a 32-bit volatile store/load, see [guarantees](docs/guarantees.md); `double` is not exact yet and still warns) |
| `SWAROG_LOWER_ALL` | `-swarog-lower-all` | Lower every intrinsic that has a lowering, even if the target has the feature (test aid) |
| `SWAROG_GENERIC_ONLY` | `-swarog-generic-only` | Never emit native 128-bit SSSE3 intrinsics; generic IR only |
| `SWAROG_CT_CHECK` | `-swarog-ct-check` | Run the constant-time checker over the crypto helpers; a violation aborts the build |
| `SWAROG_REPORT` | `-swarog-report` | Directory: one JSON report per module (`<pid>-<n>.json`): version, commit (`unknown` unless the build was configured with `-DSWAROG_COMMIT=<hex id>`), LLVM, target, opt-ins, and per function each x86 intrinsic with its action (`lowered`, `lowered-optin:<key>`, `native`) and count, plus the ISA features removed from it. A write failure aborts the build |

`-swarog-verbose` prints each lowered intrinsic. `-swarog-list-classes` (class counts), `-swarog-list-cells` (what the pass does with every intrinsic on the target CPU, the input of the support matrix), `-swarog-list-table` (the lowering-table keys) and `-swarog-list-features` (class and required feature spec of every `llvm.x86.*` name) print their listing and exit; `-swarog-strip-features` (default on) controls the target-feature rewrite. Hidden `-swarog-debug-*` options exist only for the mutation tests.

The variables `SWAROG_LOWER_ALL`, `SWAROG_GENERIC_ONLY` and `SWAROG_CT_CHECK` switch their option on when set to any value, also `0`. Besides `swarog-lower`, `opt -passes=` knows the pass names `swarog-ct-check` (the constant-time checker alone), `swarog-const-masks` and `swarog-half-sign` (LLVM 18 and 19).

**Exact target-feature rewrite.** Clang puts `target-cpu` and `target-features` on every function, and the backend would otherwise be free to select instructions the target lacks. SWARog rewrites both on each function to: the function's ISA features that the target has, plus the function's mode features (`retpoline`, `harden-sls`, `lvi-*`, `soft-float`, `prefer-*`), plus the function's negations (`-sse`, ...), with `target-cpu` set to the target. An ISA feature the target lacks is never kept or added, and a negation is never dropped, so a function built with `-mno-sse` never gets a lowering that needs SSE. The feature set of the target comes from LLVM's own subtarget tables (with a correction for AES-NI, which LLVM 18, 19 and 23 omit for Westmere through Broadwell and Silvermont).

**Classification.** Every `llvm.x86.*` intrinsic is decided by one rule in `rules/*.automagicon` ([docs/rules.md](docs/rules.md)): native-only (needs the feature), hard error, opt-in, or lowered by a named C++ function. The files are compiled into the plugin. The doc cross-check ([plugins/swarog/docs/doccheck-report.md](../../archive/2026-12-18-doccheck-report/doccheck-report.md)) counts 7126 intrinsics in Intel's Intrinsics Guide, of which 2737 reach a named `llvm.x86.*` intrinsic (the other 4389 are generic IR, which LLVM legalizes by itself, or not LLVM at all), and 190 lowering-table entries at the end of stage 4 (`-swarog-list-table`; the report is a dated snapshot, see its header; stage 5B added several hundred, see the [support matrix](docs/support-matrix.md)). That is the real scale of the work: most of AVX2 is already generic IR in clang and only needs testing; the remainder needs a table entry.

## Verification

Nothing is accepted on reading the manual alone:

- **Equivalence against native code, on every rung.** Test programs call each intrinsic on random and edge-case inputs and print a hash. The oracle is the same program compiled natively for a CPU that has the feature and run under **Intel SDE** (`-hsw`, `-nhm`, `-wsm`, `-glm`, `-icl`, ...). The lowered code is built for each rung (Merom/core2, x86-64 baseline, Ivy Bridge, Pentium M in 32-bit mode, plus a "lower everything on Haswell" rung), at `-O2` and `-O0`, run under the matching SDE chip and natively where possible, and must print the same hash. TBM is the exception: SDE does not emulate it, so the oracle is a reference implementation written from the AMD manual and anchored to published values and to the real BMI1 `bextr`.
- **ISA scans.** `tools/check-isa.sh` (objdump based) and `tools/scan-asm.sh` / `scan-asm.py` (Intel XED against a target chip) check every lowered binary for instructions the target lacks; a source mode finds hand-written inline asm, `.S` files, perlasm and Rust `asm!` that the IR pass cannot see. Both exit with 0 for clean, 1 for findings and 2 for "not checked" (a file that cannot be read, a tool error, no instruction or no source file): only 1 means that something was found. Known blind spots (for example `rep bsf` printed as `tzcnt`) are documented and tested.
- **Mutation tests.** `test/run-mutation.sh` deliberately breaks the pass (wrong CRC polynomial, broken `pcmpstr` aggregation, dropped `-sse`, `bextr` length off by one, `bzhi` index, `pdep` bit order, S-box bit flip, ShiftRows direction, wrong SHA rotate, swapped `pclmul` halves, a branching clmul, cmp predicate reduced to imm[2:0], `vcvtps2ph` ignoring MXCSR.RC, FMA NaN priority and rounding errors, the f32 round-to-odd FMA without its odd fix-up, with TwoSum missing a correction term, or with `bits | 1`, a dropped feature rule, a rule file with a wrong feature spec or a swapped argument, ...; numbered up to 210) and requires the tests to notice, each with a control that passes.
- **Constant-time checker** (`-swarog-ct-check`) for the crypto helpers: a taint walk that rejects secret-dependent branches, selects, addresses, shift amounts and divisions, run after lowering and after the full `O2` pipeline, plus a machine-code check of the final AES and SHA helpers (no conditional jump, no indexed memory operand). It is tested on bad code. It does not claim per-microarchitecture timing proofs.
- **Documentation cross-check** (`tools/doccheck/`): joins Intel's Intrinsics Guide with the clang headers of the LLVM under test and the pass's table, and parses the feature rules. Documents are downloaded at run time and never stored (see [References](#references)). `doccheck.py --check` is also a test (`table/doccheck`, needs `SWAROG_DOC_CACHE`).

A snapshot of 2026-12-19 (the test list has grown since, see [Build and test](#build-and-test); with the rules in `rules/*.automagicon`, Intel SDE 10.17, with the doc cache): `ctest` had 15 tests and all 15 pass on every tested LLVM, with SDE and (for the parts that need no SDE) without it; mutation checks 1 to 32 are all detected, none skipped. Moving the rules from C++ tables to rule files changed no output: the lowered IR and diagnostics of 925 pass invocations (307, 309 and 309 on LLVM 18, 19 and 23) are identical to those of the previous plugin, except that `-swarog-list-table` now also lists `fma` and `fmuladd`.

| LLVM | checks with SDE (failures, skipped) | equivalence | without SDE | mutations |
|---|---|---|---|---|
| 18.1.3 (Debian/Ubuntu) | 7296 (0, 1) | 6976 | 249 (0, 24) | 32/32 |
| 19.1.7 (release binaries) | 7296 (0, 1) | 6976 | 249 (0, 24) | 32/32 |
| 23.1.8 (release binaries) | 7306 (0, 1) | 6976 | 259 (0, 24) | 32/32 |

The one skipped check needs a ggml object. Checks per group (18 and 19; 23 differs only in `bmi`, 746, because pdep/pext are generic IR there, see [docs/llvm-versions.md](docs/llvm-versions.md)): `fp` 3340 (3322 equivalence), `crypto` 788 (738 equivalence), `ct` 52, `tzcnt` 47, `table` 39, `feat` 20, `neg` 12, `strip` 12, `optin` 10, `scan` 5 (1 skipped), `equiv` 1003 (1001 equivalence), `sse4` 1232 (1225 equivalence), `bmi` 736 (690 equivalence). These counts are a snapshot and change whenever tests are added.

## Stages

| Stage | Covers | Document |
|---|---|---|
| 1 | AVX2 and AVX lowering to generic IR (including the SSSE3 rung, which splits 256-bit ops into native 128-bit), exact target-feature rewrite, intrinsic classification table, opt-ins, `scan-asm`, the test harness | [ideas/swarog.md](../../ideas/swarog.md), [inventory-ggml-x86.md](../../archive/2026-12-17-inventory-ggml-x86/inventory-ggml-x86.md) |
| 2 | SSE4.2 and SSE4.1: CRC32C (not zlib CRC-32), the whole `pcmpistr/pcmpestr` family (all 128 imm8 modes), `blendv`, `dpps`, `insertps`, `mpsadbw`, `phminposuw`, `ptest`, `round` (MXCSR-honouring), `rdtscp` opt-in, mode-feature preservation, tzcnt policy | [stage2-sse4.md](../../archive/2026-12-18-stage2-sse4/stage2-sse4.md) |
| 3 | BMI1/BMI2/TBM: `bextr`, `bextri`, `bzhi`, `pdep`, `pext` (loop, or straight-line code for constant masks), inventory of LZCNT/POPCNT/ADX/MOVBE/MULX (generic IR), tzcnt/lzcnt policy | [stage3-bmi.md](../../archive/2026-12-18-stage3-bmi/stage3-bmi.md) |
| 4 | Crypto: AES-NI (constant-time bit-sliced default, opt-in table), PCLMULQDQ, SHA-1/SHA-256, VAES, VPCLMULQDQ; constant-time checker; known-answer tests (FIPS-197, NIST SHA examples, GCM) | [stage4-crypto.md](../../archive/2026-12-18-stage4-crypto/stage4-crypto.md) |
| 5A | The full x86 compatibility matrix (XED inventory, every C intrinsic on 20 rungs) and a test generator; no new lowering | [stage5-matrix.md](docs/stage5-matrix.md), [stage5-generator.md](docs/stage5-generator.md) |
| 5B | What 5A found, then SSE3 to AVX for CPUs with SSE2 only, 512-bit integer operations (F, BW, DQ, VL, CD, VBMI2), VNNI, IFMA, VBMI, GFNI, SHA-512, SM3, SM4, and AVX-512 floating point with embedded rounding | [sse3avx](docs/stage5b-sse3avx.md), [wide512](docs/stage5b-wide512.md), [intext](docs/stage5b-intext.md), [float512](docs/stage5b-float512.md), [mem512](docs/stage5b-mem512.md) (gather, scatter, half conversions), [bf16](docs/stage5b-bf16.md) |
| 5C | AVX512-FP16: arithmetic, fused forms, special functions, conversions, compares, complex numbers, and C code on `_Float16` | [fp16a](docs/stage5c-fp16a.md), [fp16b](docs/stage5c-fp16b.md) |
| R6 | AMX: tiles in memory of the thread, INT8, BF16, FP16, complex and FP8 products, for x86-64 Linux | [stage6-amx.md](docs/stage6-amx.md) |

What the lowerings of stages 2 to 4 and the later fixes still promise: [docs/guarantees.md](docs/guarantees.md). The stage reports in the table are dated and [archived](../../archive/README.md).

Measured on the ggml AVX2 kernels (`quants.c`, [inventory](../../archive/2026-12-17-inventory-ggml-x86/inventory-ggml-x86.md)): lowered for Ivy Bridge the object has 7909 instructions with 0 outside the target ISA, against 4032 native AVX2 instructions of which 953 an Ivy Bridge cannot execute. These are the stage-1 figures of December 2026; re-measured after the 2026-12 fixes with a different pipeline the object is 10366 instructions for Ivy Bridge (native 3953, 961 outside the Ivy Bridge ISA), still 0 outside the target and no libm `fmaf` call (see the end of the inventory). Code size and speed cost are real; the point is correct code on the target, not parity with native.

## The Rust intrinsic matrix

`rust-matrix/` runs every `core::arch::x86_64` / `x86` intrinsic of a Rust toolchain through the pass and reports, per intrinsic and per target CPU, whether it lowered, ran and matched a native oracle ([README](rust-matrix/README.md), [RESULTS](rust-matrix/RESULTS.md)). The table below is history: LLVM 18 (Rust 1.81.0) at the stage 3 tip, **before** stage 4, the 2026-12 fixes and stage 5B. A full re-run of 2026-12-18, after stage 4 and the fixes, is in RESULTS.md ("Full re-run"): 0 MISMATCH on core2 and x86-64. The state of every Rust function with the current plugin (Rust on LLVM 23; what the pass does with it, not a comparison of results) is in `matrix/x86/states-rust-llvm23.json`, and as a page on the website's compatibility pages.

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

- x86 only. The AVX-512 ladder is partial: most of it is lowered since stage 5B, AVX512-FP16 since stage 5C, but AVX512ER is refused, and so is most of AVX10.2. AMX runs in software in 64-bit Linux programs only (per feature: [stage5-matrix.md](docs/stage5-matrix.md)).
- Lowerings cost instructions and speed (for example a software AES round is about 250 to 440 instructions; a `pclmulqdq` is about 215 instructions with 32 multiplies; `pdep`/`pext` with a runtime mask loop over the set bits and are not constant time).
- Exception flags are not reproduced in general; NaN payloads are outside the exactness claim of some float lowerings (`dpps`).
- On 32-bit targets without SSE (`pentium2`, `i586`, `i486`, `i386`) for `float`, and without SSE2 (`pentium3` included) for `double`, LLVM uses the 80-bit x87 unit. By default (`SWAROG_X87=fast`) the pass emits one warning per module (and records `x87` in the JSON report). `SWAROG_X87=exact` rounds every computed `float` to 32 bits through a volatile store/load at the end of the optimizer; x87 NaN differences (SNaN quietening on `fld`, largest-significand selection among two NaNs) remain documented, and `double` is not exact yet.
- The IR pass cannot see assembly. In `.s` and `.S` files of C and C++ projects and of Rust crates `swarog-as` replaces general-purpose instructions and SSE3 to SSE4.2 ([docs/assembly.md](docs/assembly.md)); in inline assembly the pass replaces blocks of one such instruction; AVX and later and all other blocks stay; `scan-asm src` finds them.
- Tested on LLVM 18, 19 and 23 only; 20 to 22 build but are not tested, 16 and 17 do not build (see [docs/llvm-versions.md](docs/llvm-versions.md)).

Bugs found by the matrix and the doc cross-check. The first five were fixed on 2026-12-18 and are described, with their regression tests and mutation checks, in [fixes-2026-12.md](../../archive/2026-12-18-fixes-2026-12/fixes-2026-12.md) (dated); the matrix numbers below and in `rust-matrix/RESULTS.md` still show the state **before** the fixes.

1. **`_mm_cmp_ps/pd/sd` predicates 8..15 and 24..31 without AVX** (silently wrong results): fixed. The immediate now decides the feature requirement and the call is lowered through the 32-entry `fcmp` table (also `_mm256_cmp_ps/pd` below AVX).
2. **FMA lowering and NaN inputs:** fixed. The value comes from an exact software fused multiply-add (no libm `fmaf`): for f32 on targets with SSE2 the product is formed exactly in double and the sum is rounded to odd before the final rounding to float (Boldo and Melquiond, IEEE TC 2008; inline vector code), otherwise an exact integer helper (always for f64). The NaN rules of the SDM are implemented. The f32 SSE2 path follows MXCSR.RC, DAZ and FTZ (the generated tests of stage 5 run it under them; their results exist for LLVM 18). What remains: f64, and f32 through the integer helper (targets without SSE2, or `SWAROG_FMA_IMPL=int`), always round to nearest even and do not model MXCSR.DAZ; AVX-512 forms with an embedded rounding mode use another path, which rounds by that mode; and for two NaN multiplicands native code is not stable (it depends on which 132/213/231 form LLVM picked), so the lowering implements the definition of the intrinsic.
3. **VPCLMULQDQ 256/512 on Ivy Bridge and Haswell (`llc` abort):** fixed. The feature rules are now per width (`vpclmulqdq+avx`, `vpclmulqdq+avx512f`; likewise `vaes`).
4. **Fatal errors on immediates** (`vcvtps2ph`, `mpsadbw`, non-constant gather scale): fixed. They are per-function diagnostics now, and `vcvtps2ph` handles every rounding immediate, including MXCSR.RC.
5. **Weak AVX-512 and other feature rules:** fixed. Each `llvm.x86.*` name has its own feature spec (`-swarog-list-features`); `doccheck.py --check` reports 0 FEATURE-MISMATCH and 40 documented differences (314 before).
6. **Still open, by design:** `_mm512_reduce_add_ps` / `_mm512_reduce_mul_ps` differ from native on Haswell by reduction order (stdarch uses an unordered reduction; FP reassociation, not changed), and 6 cells of the Pentium M column stay MISMATCH because the i686 oracle build does not fold an `fneg` into the FMA instruction, so the oracle itself returns a negated NaN (see [guarantees.md](docs/guarantees.md#fma-without-fma-hardware)).

Full lists: [rust-matrix/RESULTS.md](rust-matrix/RESULTS.md) and [doccheck-report.md](../../archive/2026-12-18-doccheck-report/doccheck-report.md) (dated).

## Roadmap

A long-running hobby project spread over months; quality over speed.

1. Stage 4 crypto (done).
2. **Split the pass into per-family modules** (`lib/families/<family>.cpp`, plus per-family test files) so that several contributors or agents can work in parallel. The registration tables already are per-family rule files (`rules/`), and the lowerings of stage 5B are per-package files (`lib/lower/*.inc`); the older ones are still in `lib/SWARogLower.cpp`. At the same time **port to LLVM 16 to 23**: one source with version guards, one plugin build per LLVM major, and the full test matrix per version. LLVM 19 and 23 are done (2026-12-18, [docs/llvm-versions.md](docs/llvm-versions.md)); 16, 17 and 20 to 22 remain.
3. **Work list from the official documentation** (`tools/doccheck/`): the Intel Intrinsics Guide, the SDM and the AMD APM.
4. **Doc-driven work packages** cut by family and operation, sized by weight: simple (saturating arithmetic, compares, min/max, logic) about 25 per package; medium (pack/unpack, in-lane shuffles, variable shifts, conversions) 10 to 15; hard (`pcmpistr`, cross-lane permutes, gather/scatter, AVX-512 masking with zeroing, VNNI, AES) 2 to 5. A package is done when the semantics are cited from the SDM/APM, edge cases are listed, SDE-oracle equivalence holds on every rung and every LLVM version, there is at least one mutation check, and ISA scans are clean.
5. **Priority:** what llama.cpp, ggml and bitnet.cpp use first, then the rest of AVX2, then the core AVX-512 families. Stage 5 is the full x86 compatibility matrix ([roadmap](../../docs/roadmap.md#swarog-integration)).
6. **Acceptance test:** Microsoft's bitnet.cpp (BitNet b1.58 2B-4T, I2_S) built through SWARog on an Ivy Bridge; its `--temp 0` output must match the native AVX2 build run under SDE, and its speed is measured on a quiet machine.
7. **Later:** other architectures (ARM NEON/SVE, RISC-V V) as in the original idea. Koval integration for C/C++ and Rust is done ([docs/koval-integration.md](docs/koval-integration.md)).

## Build and test

Requirements: an LLVM with its CMake files, `clang`, `opt`, `llc`, `llvm-tblgen` and `llvm-config` (tested: the Debian/Ubuntu LLVM 18 packages `llvm-18-dev`, `clang-18`; the official LLVM 19.1.7 and 23.1.8 release binaries), CMake 3.16 or newer, a C++17 compiler, Python 3, `objdump`. Optional: Intel SDE (download it yourself; it is not stored here) for the oracle tests.

One build directory per LLVM major; `LLVM_DIR` selects the LLVM, and the tests of that build use the clang/opt/llc/llvm-tblgen of the same LLVM (never a mix):

```bash
cd plugins/swarog
cmake -S . -B build-llvm18 -DLLVM_DIR=/usr/lib/llvm-18/lib/cmake/llvm -DSDE=$SDE_DIR/sde64
cmake -S . -B build-llvm23 -DLLVM_DIR=$LLVM23/lib/cmake/llvm -DSDE=$SDE_DIR/sde64
cmake --build build-llvm23            # -> build-llvm23/SWARogLower-llvm23.so
ctest --test-dir build-llvm23 --output-on-failure
```

Without `-DSDE` (or `SDE` in the environment) the SDE-dependent parts are skipped and the rest runs. Test groups (`ctest` tests `swarog-<group>`): `equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp helpers runtime sse3avx wide512 intext float512 mem512 bf16 fp16a fp16b amx asm badactor matrix` (`badactor`: findings of the [adversarial reviews](../../docs/development.md)), plus `swarog-x86` (the stage 5 matrix checks and a subset of the generated tests; `SWAROG_X86_FULL=1` for all), `swarog-helpers-rust` (the helpers as Rust code), `swarog-rules` (rule files, schema and generator) and `swarog-mutation` (the mutation checks). The build needs a `rustc` on the same LLVM major or an older one for the [bitcode helpers](docs/helpers.md) (`-DSWAROG_HELPER_RUSTC`). To run one group directly:

```bash
LLVM_BIN=$LLVM23/bin PLUGIN=build-llvm23/SWARogLower-llvm23.so SDE=$SDE_DIR/sde64 GROUPS_RUN="sse4" test/run-tests.sh
```

A rung of an equivalence test passes when its program builds, exits with status 0 and prints exactly what the oracle prints. At its end `test/run-tests.sh` sorts every compiler crash of the run (`tools/crash-sort.py`): a refusal with the pass's own message, a deliberate test (`test/known-crashes.txt`), a bug of SWARog (fails the run), or a candidate for an LLVM bug.

Environment used by the tools: `LLVM_BIN` (bin directory of the LLVM; without it the scripts use `clang-18`, `opt-18`, ...; see `test/llvm-env.sh`), `PLUGIN` (default `build/SWARogLower-llvm<major>.so`), `SDE`, `WORK` (scratch directory), `CLANG`/`OPT`/`LLC` (single-tool overrides, must be the same major), `XED` (path to `xed64`) or `SDE_DIR` (an SDE kit, for `xed64`) for `scan-asm`, `SWAROG_XED_DIR` (a clone of Intel XED) for `doccheck`, `SWAROG_DOC_CACHE` (download directory for `doccheck`). Test-only variables: `SDE32` (32-bit SDE, default `SDE` without `64`), `SHA_CHIP` and `VAES_CHIP` (SDE chips of the SHA and VAES tests), `GGML_INV` (directory with ggml objects for one optional scan test), `SWAROG_CLMUL_BULK` (random pairs in `crypto/clmul_bulk`), `DPPS_NAN_REFERENCE` (another expected value in `test/dpps-nan-order.sh`), `SWAROG_NO_LIB32` (`tools/x86matrix/gentest.py` behaves as on a system without the 32-bit C library). `test/fuzz-bf16/run.sh` compares random BF16 programs with a native build; it is not part of `ctest` (see its header). Several steps are CPU-heavy; do not run them on a busy shared machine. The Rust matrix needs a private rustup home with a Rust whose LLVM major equals the plugin's; see [rust-matrix/README.md](rust-matrix/README.md).

## References

The repository **cites** Intel and AMD documents and never stores them (no PDFs, no XML, no copied pseudocode). They are downloaded at run time by `tools/doccheck/doccheck.py`, which prints their hashes. Sources, revisions and the citation index are in [docs/references.md](docs/references.md): the Intel SDM, the Intel Intrinsics Guide data, the AMD64 APM, Intel XED, and the `IntrinsicsX86.td` and clang headers of each tested LLVM.

The Boyar-Peralta depth-16 AES S-box circuit used for constant-time AES is from J. Boyar and R. Peralta, *A Small Depth-16 Circuit for the AES S-Box* (IFIP SEC 2012); the gate list was written out from the paper, not copied from licensed code (details in [guarantees.md](docs/guarantees.md#crypto)).

## License

MIT, as the rest of the repository.
