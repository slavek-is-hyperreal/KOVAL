# SWARog Rust intrinsic matrix: results

State of 2026-12-18; current: [support-matrix.md](../docs/support-matrix.md) and `plugins/swarog/matrix/x86/states-rust-llvm23.json`.

Generated tables below come from `report.py` (see README.md). **The tables are the measured stage-3 run (2026-12-17/18): SWARog tip `b12be7f`, plugin built against LLVM 18.1.7.** They were not regenerated after stage 4 or after the 2026-12 fixes; the status of every finding and the after-fix numbers (a re-run of the affected units only) are in the next section.

## Toolchain

- Rust 1.81.0 (eeb90cda1 2024-09-04), `rustc -vV`: LLVM 18.1.7. Installed with rustup into a private `RUSTUP_HOME` (components `rustc`, `rust-std`, `rust-src`, `i686-unknown-linux-gnu` std); rustup verified the components against the signed channel manifest. Channel manifest sha256 (`multirust-channel-manifest.toml`): `5596679723faf7e637722a18521e06049b3ea37dd87d4c9898988fbb564fb294`.
- 1.81.0 is the newest release on LLVM 18 (1.82 moved to 19). stdarch AVX-512 is unstable there, so units use `RUSTC_BOOTSTRAP=1` and `#![feature(...)]`; `-Z merge-functions=disabled` keeps each `t_` function a real definition.
- Pipeline: `rustc --emit=llvm-bc`, `opt-18 -passes=swarog-lower`, `llc-18`, `clang-18` link, run under Intel SDE. Oracle: same bitcode, not lowered, built for the chip that has the feature, run under SDE.
- Another LLVM major needs a plugin and a Rust of that major (`LLVM_MAJOR`); results are kept per major.

## Real SWARog findings of the stage-3 run, and their status

Status of each finding (fixes are described in [fixes-2026-12.md](../../../archive/2026-12-18-fixes-2026-12/fixes-2026-12.md)):

| # | Finding | Status |
|---|---|---|
| 1 | `_mm_cmp_ps/pd/sd` predicates 8..15, 24..31 wrong without AVX | fixed |
| 2 | FMA lowering differs from hardware for NaN inputs (and links libm `fmaf`) | fixed; the lowering no longer uses libm. Remaining: rounding is always to nearest even, MXCSR.DAZ not modelled, 6 pentium-m cells where the oracle itself is not stable (below) |
| 3 | `_mm512_reduce_add_ps` / `_mm512_reduce_mul_ps` differ on haswell | open by design: unordered FP reduction (reassociation), documented |
| 4 | `llvm.x86.pclmulqdq.256/.512` not refused on ivybridge (`llc` abort) | fixed (per-width feature rules; stage 4 already lowered these on core2 and x86-64) |
| 5 | Fatal errors abort the whole module (`vcvtps2ph`, `mpsadbw`, gather scale) | fixed: per-function diagnostics |
| 6 | No ISA-BAD, SIGILL or CRASH cell | a result, not a bug; true for the stage-3 run |

The weak AVX-512 feature rules ([doccheck-report.md](../../../archive/2026-12-18-doccheck-report/doccheck-report.md)) did not come from the matrix; they are fixed too
([fixes-2026-12.md](../../../archive/2026-12-18-fixes-2026-12/fixes-2026-12.md), row 5).

Numbers after the fixes. Only the affected units were re-run (stage-4 plugin -> fixed plugin, per target
core2 / x86-64 / ivybridge / pentium-m); the full matrix was not regenerated, so the totals below this
section are not the after-fix totals:
- fma.hsw: MISMATCH 10/10/10/6, UNSUPPORTED 8 each -> OK 32/32/32, pentium-m OK 31 + 1 MISMATCH.
- avx512f.skx.0/1/7 (FMA families): FMA cells with MISMATCH 96 -> 5 (all pentium-m); skx.0 OK
  263 -> 282, skx.1 OK 25 -> 71, skx.7 OK 55 -> 79 (UNSUPPORTED down accordingly).
- The 6 remaining pentium-m MISMATCH cells (1 in `fma`, 5 in `avx512f`: `_mm256_fmsubadd_ps`,
  `_mm*_maskz/mask3_fmsubadd_ps`, `_mm_maskz_fnmadd/fnmsub_sd`): the i686 oracle build did not fold the
  `fneg` into the instruction (`vfmaddsub231ps` / `vfmadd213sd` on a negated operand), so native code
  returns the negated NaN; the x86_64 oracle folds it (`vfmsubadd213ps` / `vfnmadd213sd`) and matches.
- f16c.ivb: UNSUPPORTED 2 -> 0 (OK 4) on core2 / x86-64 / pentium-m.
- avx.ivb: MISMATCH 3 -> 0 (`_mm_cmp_ps/pd/sd`), UNSUPPORTED 42 -> 40 (`_mm256_cmp_ps/pd` lowered).
- vpclmulqdq.icx: LLC-ERROR 2 on ivybridge/haswell in the stage-3 run -> OK 2 (already fixed by
  stage 4; the feature rules now also require AVX / AVX512F).

The driver keeps the pass's internal helpers (`swarog.*`) when it bisects with `llvm-extract`.

Findings as written at the time of the stage-3 run (the descriptions are historical; see the status above):

1. **`_mm_cmp_ps/pd/sd` predicates 8..15 and 24..31 are wrong without AVX** (core2, x86-64, pentium-m; not ivybridge/haswell where it stays native). With a=[1,NaN,2,NaN], b=[1,1,NaN,NaN] the lowered result for e.g. EQ_UQ(8) is [T,F,F,F] where the hardware gives [T,T,T,T]; FALSE_OQ(11) returns non-zero lanes. The SSE `cmpps` immediate is evidently reduced to 0..7 and the ordered/unordered and signalling bits are lost. Silent wrong code.
2. **FMA lowering differs from hardware for NaN inputs.** `fma` becomes `llvm.fma` and then libm `fmaf`/`fma`. When more than one operand is a NaN, the NaN payload that is returned differs from vfmadd (200 of 1728 operand combinations in a test with distinct NaN payloads; all non-NaN inputs match). Affects `_mm*_fmadd/fmsub/fnmadd/fnmsub_*` and the AVX-512 FMA family on core2, x86-64, ivybridge, pentium-m. Also links `fmaf` from libm (fine here, absent in freestanding builds).
3. **`_mm512_reduce_add_ps` / `_mm512_reduce_mul_ps` mismatch on haswell**: stdarch uses an unordered FP reduction, so the legalised reduction order differs from the native AVX-512 one. Probably expected FP reassociation, listed for completeness.
4. **`llvm.x86.pclmulqdq.256/.512` (VPCLMULQDQ) are not refused on ivybridge**: the pass lets them through and `llc` aborts with "Do not know how to split the result of this operator!" (`_mm256_clmulepi64_epi128`, `_mm512_clmulepi64_epi128`). Expected: a clean SWARog diagnostic.
5. **Fatal errors abort the whole module.** `report_fatal_error("swarog: vcvtps2ph only supports round-to-nearest-even ...")` (f16c `_mm_cvtps_ph`/`_mm256_cvtps_ph` with a non-zero rounding immediate) kills `opt` with a stack trace and no per-function list, unlike the normal "cannot lower ... in function" diagnostics. The driver bisects to find the culprit. The same style exists for `mpsadbw` and gather scale non-constants.
6. No ISA-BAD, SIGILL or CRASH cell on any lowered binary: `check-isa.sh` and `scan-asm.sh bin` report 0 out-of-target instructions for every unit and target. No SWARog-related crash of the generated programs.

## Full re-run after the 2026-12 fixes (2026-12-18)

LLVM 18, Rust 1.81.0, the plugin from `dev` after the fixes and the LLVM 19/23
port, all units and all five targets (`results.csv` is this run; the tables
further down are the original stage-3 measurement, kept for comparison).

| status | core2 | x86-64 | ivybridge | haswell | pentium-m |
|---|---|---|---|---|---|
| OK | 2637 | 2659 | 2437 | 2186 | 2621 |
| NATIVE | 350 | 323 | 616 | 867 | 306 |
| RAN-NATIVE | 6 | 6 | 10 | 10 | 6 |
| COMPILED | 21 | 21 | 21 | 21 | 2 |
| HARDERR | 10 | 10 | 6 | 6 | 8 |
| UNSUPPORTED | 1403 | 1408 | 1335 | 1335 | 1382 |
| MISMATCH | 0 | 0 | 2 | 2 | 6 |
| LLC-ERROR | 126 | 126 | 126 | 126 | 126 |
| NOORACLE | 10 | 10 | 10 | 10 | 4 |
| RUSTC-REJECT | 1 | 1 | 1 | 1 | 20 |
| SKIP | 61 | 61 | 61 | 61 | 65 |

Against the stage-3 run: OK +164 on core2 (2473 → 2637), MISMATCH 38 → 0 on
core2 and x86-64, LLC-ERROR 162 → 126 per target.

- **MISMATCH left:** `_mm512_reduce_add_ps` / `_mm512_reduce_mul_ps` on
  ivybridge and haswell (floating-point reassociation, expected, see the
  findings above); on pentium-m the `fmsubadd`/`maskz_fnmadd_sd`/
  `maskz_fnmsub_sd` cells, which come from the i686 reference build not
  folding the negation ([fixes-2026-12.md](../../../archive/2026-12-18-fixes-2026-12/fixes-2026-12.md)), not from the lowering.
- **HARDERR:** only RDRAND/RDSEED, RTM (`_xbegin`, `_xabort`, `_xtest`) and
  `__rdtscp` (opt-in), as designed. The SWARog Runtime (roadmap) would turn
  RDRAND/RDSEED and RDTSCP into faithful lowerings.
- **LLC-ERROR:** all 126 are `couldn't allocate ... register for constraint
  'Yk'/'v'`: stdarch implements these AVX-512BW/VBMI2/F intrinsics with
  inline `asm!`, which an IR pass cannot see (unchanged diagnosis).
- **NOORACLE (new, open):** 10 AVX-512F scalar conversions (`_mm_cvti32_ss`,
  `_mm_cvtu64_sd`, ...): the reference program produced no result under SDE;
  the lowered side compiled. To be investigated in the matrix driver.
- **Driver fix in this run:** splitting a module with `llvm-extract` failed
  when the module had no SWARog helper functions (an `--rfunc` pattern that
  matches nothing is an error), which had marked whole AVX-512BW/VBMI2 units
  as LLC-ERROR. The helpers are now kept only when present.

## LLC-ERROR cells (not SWARog lowering bugs, inline asm)

162 intrinsics in `avx512f` (109), `avx512bw` (41) and `avx512vbmi2` (12) fail in `llc` on every lowered target with "couldn't allocate ... register for constraint 'v'/'x'/'Yk'". In Rust 1.81 stdarch these (masked load/store/expandload, `loadu_epi8`, `cmpneq_epu*_mask`, ...) are implemented with inline `asm!`, which the IR pass cannot see or lower. This is the case `scan-asm.sh src` exists for. Newer stdarch (1.100) implements most of them as generic IR, so a run with the LLVM 23 toolchain should move many of these cells to OK or UNSUPPORTED.

## Skipped (not tested), why

- 53-65 intrinsics per arch: results undefined by definition (`undefined`, upward casts), machine state (`xsave*`, `fxsave*`, `_mm_getcsr`), privileged or system (`monitor/mwait`, prefetch-like), Key Locker/AMX/UINTR, f16-scalar signatures, `_xend` (faults outside a transaction), and the `bt` family (`_bittest*`: bit offset unbounded vs. the test buffer, a generator limitation).
- RDRAND/RDSEED/RTM/CPUID/RDTSC are run in a "special" unit, hash not compared (RAN-NATIVE) when the target has them, and HARDERR otherwise.
- SSE4a and TBM have no SDE chip (COMPILED = built, no oracle).
- RUSTC-REJECT: intrinsics whose chosen immediate stdarch rejected (generator limitation, e.g. combined rounding/SAE immediates); see `lists/`.
- 8 FP-heavy classes use only 3 input sets per intrinsic and fixed immediates; MISMATCH-free means "equal on those inputs", not a proof.


## LLVM 18

### Totals per target (intrinsic count by status)

| status | core2 | x86-64 | ivybridge | haswell | pentium-m |
|---|---|---|---|---|---|
| OK | 2473 | 2495 | 2287 | 2103 | 2465 |
| NATIVE | 350 | 323 | 610 | 861 | 306 |
| RAN-NATIVE | 6 | 6 | 10 | 10 | 6 |
| COMPILED | 21 | 21 | 21 | 21 | 2 |
| HARDERR | 24 | 24 | 20 | 20 | 22 |
| UNSUPPORTED | 1463 | 1468 | 1388 | 1356 | 1442 |
| MISMATCH | 38 | 38 | 37 | 2 | 30 |
| LLC-ERROR | 162 | 162 | 164 | 164 | 162 |
| RUSTC-REJECT | 27 | 27 | 27 | 27 | 46 |
| SKIP | 122 | 122 | 122 | 122 | 130 |

### Families x targets

| family | n | core2 | x86-64 | ivybridge | haswell | pentium-m |
|---|---|---|---|---|---|---|
| abm | 4 | ok:4 | ok:4 | ok:2 nat:2 | nat:4 | ok:2 |
| adx | 6 | ok:2 nat:4 | ok:2 nat:4 | ok:2 nat:4 | ok:2 nat:4 | ok:1 nat:2 |
| aes | 6 | hard:6 | hard:6 | hard:6 | hard:6 | hard:6 |
| avx | 185 | ok:129 unsup:42 MISMATCH:3 | ok:129 unsup:42 MISMATCH:3 | nat:174 | nat:174 | ok:128 unsup:42 MISMATCH:3 |
| avx2 | 195 | ok:195 | ok:195 | ok:195 | nat:195 | ok:185 |
| avx512bf16 | 24 | unsup:24 | unsup:24 | unsup:24 | unsup:24 | unsup:24 |
| avx512bitalg | 24 | ok:18 unsup:6 | ok:18 unsup:6 | ok:18 unsup:6 | ok:18 unsup:6 | ok:18 unsup:6 |
| avx512bw | 742 | ok:571 unsup:130 LLC-ERR:41 | ok:571 unsup:130 LLC-ERR:41 | ok:571 unsup:130 LLC-ERR:41 | ok:571 unsup:130 LLC-ERR:41 | ok:571 unsup:130 LLC-ERR:41 |
| avx512cd | 42 | ok:24 unsup:18 | ok:24 unsup:18 | ok:24 unsup:18 | ok:24 unsup:18 | ok:24 unsup:18 |
| avx512f | 2549 | ok:1295 unsup:1084 MISMATCH:25 LLC-ERR:109 rej:26 | ok:1295 unsup:1084 MISMATCH:25 LLC-ERR:109 rej:26 | ok:1307 unsup:1070 MISMATCH:27 LLC-ERR:109 rej:26 | ok:1356 unsup:1046 MISMATCH:2 LLC-ERR:109 rej:26 | ok:1293 unsup:1060 MISMATCH:21 LLC-ERR:109 rej:26 |
| avx512ifma | 6 | unsup:6 | unsup:6 | unsup:6 | unsup:6 | unsup:6 |
| avx512vbmi | 30 | unsup:30 | unsup:30 | unsup:30 | unsup:30 | unsup:30 |
| avx512vbmi2 | 150 | ok:114 unsup:24 LLC-ERR:12 | ok:114 unsup:24 LLC-ERR:12 | ok:114 unsup:24 LLC-ERR:12 | ok:114 unsup:24 LLC-ERR:12 | ok:114 unsup:24 LLC-ERR:12 |
| avx512vnni | 36 | unsup:36 | unsup:36 | unsup:36 | unsup:36 | unsup:36 |
| avx512vpopcntdq | 18 | ok:18 | ok:18 | ok:18 | ok:18 | ok:18 |
| bmi | 6 | ok:6 | ok:6 | ok:6 | nat:6 | - |
| bmi1 | 8 | ok:8 | ok:8 | ok:8 | nat:8 | ok:8 |
| bmi2 | 8 | ok:8 | ok:8 | ok:8 | nat:8 | ok:4 |
| bswap | 2 | nat:2 | nat:2 | nat:2 | nat:2 | nat:1 |
| bt | 8 | - | - | - | - | - |
| cpuid | 3 | ran-nat:3 | ran-nat:3 | ran-nat:3 | ran-nat:3 | ran-nat:3 |
| f16c | 4 | ok:2 unsup:2 | ok:2 unsup:2 | nat:4 | nat:4 | ok:2 unsup:2 |
| fma | 32 | ok:14 unsup:8 MISMATCH:10 | ok:14 unsup:8 MISMATCH:10 | ok:14 unsup:8 MISMATCH:10 | nat:32 | ok:18 unsup:8 MISMATCH:6 |
| fxsr | 4 | - | - | - | - | - |
| gfni | 27 | unsup:27 | unsup:27 | unsup:27 | unsup:27 | unsup:27 |
| pclmulqdq | 1 | unsup:1 | unsup:1 | nat:1 | nat:1 | unsup:1 |
| rdrand | 6 | hard:6 | hard:6 | ran-nat:3 hard:3 | ran-nat:3 hard:3 | hard:4 |
| rdtsc | 2 | ran-nat:1 hard:1 | ran-nat:1 hard:1 | ran-nat:2 | ran-nat:2 | ran-nat:1 hard:1 |
| rtm | 5 | ran-nat:1 hard:3 | ran-nat:1 hard:3 | ran-nat:1 hard:3 | ran-nat:1 hard:3 | ran-nat:1 hard:3 |
| sha | 7 | unsup:7 | unsup:7 | unsup:7 | unsup:7 | unsup:7 |
| sse | 110 | nat:99 | nat:99 | nat:99 | nat:99 | nat:96 |
| sse2 | 221 | nat:218 ran-nat:1 | nat:218 ran-nat:1 | nat:218 ran-nat:1 | nat:218 ran-nat:1 | nat:207 ran-nat:1 |
| sse3 | 11 | nat:11 | ok:6 unsup:5 | nat:11 | nat:11 | ok:6 unsup:5 |
| sse41 | 60 | ok:60 | ok:60 | nat:60 | nat:60 | ok:53 |
| sse42 | 19 | ok:5 unsup:14 | ok:5 unsup:14 | nat:19 | nat:19 | ok:4 unsup:12 |
| sse4a | 4 | comp:2 unsup:2 | comp:2 unsup:2 | comp:2 unsup:2 | comp:2 unsup:2 | comp:2 unsup:2 |
| ssse3 | 16 | nat:16 | ok:16 | nat:16 | nat:16 | ok:16 |
| tbm | 20 | comp:19 rej:1 | comp:19 rej:1 | comp:19 rej:1 | comp:19 rej:1 | rej:20 |
| vaes | 8 | hard:8 | hard:8 | hard:8 | hard:8 | hard:8 |
| vpclmulqdq | 2 | unsup:2 | unsup:2 | LLC-ERR:2 | LLC-ERR:2 | unsup:2 |
| xsave | 14 | - | - | - | - | - |

### Real findings (MISMATCH / CRASH / SIGILL / LLC-ERROR / ISA-BAD / PLUGIN-CRASH / RUSTC-ERROR)

Stage-3 run. The MISMATCH lines for `avx` (cmp), `fma` and the FMA families of `avx512f`, and the `vpclmulqdq` LLC-ERROR lines, are fixed (see the status section above); the `_mm512_reduce_*` mismatches and the inline-asm LLC-ERRORs remain.

- **MISMATCH** `avx` on `core2` (3): `_mm_cmp_pd`, `_mm_cmp_ps`, `_mm_cmp_sd`  (e.g. got c389ea33bfebe264 want 7f50a4606c74534c)
- **MISMATCH** `avx` on `x86-64` (3): `_mm_cmp_pd`, `_mm_cmp_ps`, `_mm_cmp_sd`  (e.g. got c389ea33bfebe264 want 7f50a4606c74534c)
- **MISMATCH** `avx` on `pentium-m` (3): `_mm_cmp_pd`, `_mm_cmp_ps`, `_mm_cmp_sd`  (e.g. got c389ea33bfebe264 want 7f50a4606c74534c)
- **MISMATCH** `avx512f` on `core2` (25): `_mm256_mask3_fmadd_ps`, `_mm256_mask3_fmsub_ps`, `_mm256_mask3_fnmadd_ps`, `_mm256_mask3_fnmsub_ps`, `_mm256_maskz_fmsub_ps`, `_mm256_maskz_fnmadd_pd`, `_mm256_maskz_fnmadd_ps`, `_mm256_maskz_fnmsub_pd`, `_mm256_maskz_fnmsub_ps`, `_mm512_fmadd_ps`, `_mm512_fmsub_ps`, `_mm512_fnmadd_ps`, `_mm512_fnmsub_ps`, `_mm512_mask3_fmadd_ps`, `_mm512_mask3_fmsub_ps`, `_mm512_mask3_fnmadd_ps`, `_mm512_mask3_fnmsub_ps`, `_mm_mask3_fmadd_ps`, `_mm_mask3_fmsub_ps`, `_mm_mask3_fnmadd_ps`, `_mm_mask3_fnmsub_ps`, `_mm_maskz_fmsub_ps`, `_mm_maskz_fnmadd_pd`, `_mm_maskz_fnmsub_pd`, `_mm_maskz_fnmsub_ps`  (e.g. got 1184bc547b07f7a5 want 104a42b50048295d)
- **MISMATCH** `avx512f` on `x86-64` (25): `_mm256_mask3_fmadd_ps`, `_mm256_mask3_fmsub_ps`, `_mm256_mask3_fnmadd_ps`, `_mm256_mask3_fnmsub_ps`, `_mm256_maskz_fmsub_ps`, `_mm256_maskz_fnmadd_pd`, `_mm256_maskz_fnmadd_ps`, `_mm256_maskz_fnmsub_pd`, `_mm256_maskz_fnmsub_ps`, `_mm512_fmadd_ps`, `_mm512_fmsub_ps`, `_mm512_fnmadd_ps`, `_mm512_fnmsub_ps`, `_mm512_mask3_fmadd_ps`, `_mm512_mask3_fmsub_ps`, `_mm512_mask3_fnmadd_ps`, `_mm512_mask3_fnmsub_ps`, `_mm_mask3_fmadd_ps`, `_mm_mask3_fmsub_ps`, `_mm_mask3_fnmadd_ps`, `_mm_mask3_fnmsub_ps`, `_mm_maskz_fmsub_ps`, `_mm_maskz_fnmadd_pd`, `_mm_maskz_fnmsub_pd`, `_mm_maskz_fnmsub_ps`  (e.g. got 1184bc547b07f7a5 want 104a42b50048295d)
- **MISMATCH** `avx512f` on `ivybridge` (27): `_mm256_mask3_fmadd_ps`, `_mm256_mask3_fmsub_ps`, `_mm256_mask3_fnmadd_ps`, `_mm256_mask3_fnmsub_ps`, `_mm256_maskz_fmsub_ps`, `_mm256_maskz_fnmadd_pd`, `_mm256_maskz_fnmadd_ps`, `_mm256_maskz_fnmsub_pd`, `_mm256_maskz_fnmsub_ps`, `_mm512_fmadd_ps`, `_mm512_fmsub_ps`, `_mm512_fnmadd_ps`, `_mm512_fnmsub_ps`, `_mm512_mask3_fmadd_ps`, `_mm512_mask3_fmsub_ps`, `_mm512_mask3_fnmadd_ps`, `_mm512_mask3_fnmsub_ps`, `_mm512_reduce_add_ps`, `_mm512_reduce_mul_ps`, `_mm_mask3_fmadd_ps`, `_mm_mask3_fmsub_ps`, `_mm_mask3_fnmadd_ps`, `_mm_mask3_fnmsub_ps`, `_mm_maskz_fmsub_ps`, `_mm_maskz_fnmadd_pd`, `_mm_maskz_fnmsub_pd`, `_mm_maskz_fnmsub_ps`  (e.g. got 1184bc547b07f7a5 want 104a42b50048295d)
- **MISMATCH** `avx512f` on `haswell` (2): `_mm512_reduce_add_ps`, `_mm512_reduce_mul_ps`  (e.g. got 0e777a57f928ef3e want 148211dce80604be)
- **MISMATCH** `avx512f` on `pentium-m` (21): `_mm256_mask3_fmadd_ps`, `_mm256_mask3_fmsub_ps`, `_mm256_mask3_fnmadd_ps`, `_mm256_mask3_fnmsub_ps`, `_mm256_maskz_fmsub_ps`, `_mm256_maskz_fnmadd_pd`, `_mm256_maskz_fnmadd_ps`, `_mm256_maskz_fnmsub_pd`, `_mm256_maskz_fnmsub_ps`, `_mm512_fmadd_ps`, `_mm512_fmsub_ps`, `_mm512_fnmadd_ps`, `_mm512_fnmsub_ps`, `_mm512_mask3_fmadd_ps`, `_mm512_mask3_fmsub_ps`, `_mm512_mask3_fnmadd_ps`, `_mm512_mask3_fnmsub_ps`, `_mm_maskz_fmsub_ps`, `_mm_maskz_fnmadd_pd`, `_mm_maskz_fnmsub_pd`, `_mm_maskz_fnmsub_ps`  (e.g. got 54d24e7937a8ccdd want 104a42b50048295d)
- **MISMATCH** `fma` on `core2` (10): `_mm256_fmadd_ps`, `_mm256_fmsub_ps`, `_mm256_fnmadd_ps`, `_mm256_fnmsub_ps`, `_mm_fmadd_ps`, `_mm_fmsub_ps`, `_mm_fnmadd_ps`, `_mm_fnmadd_sd`, `_mm_fnmsub_ps`, `_mm_fnmsub_sd`  (e.g. got 7418208fd9721177 want 07ca5aa31fce06ef)
- **MISMATCH** `fma` on `x86-64` (10): `_mm256_fmadd_ps`, `_mm256_fmsub_ps`, `_mm256_fnmadd_ps`, `_mm256_fnmsub_ps`, `_mm_fmadd_ps`, `_mm_fmsub_ps`, `_mm_fnmadd_ps`, `_mm_fnmadd_sd`, `_mm_fnmsub_ps`, `_mm_fnmsub_sd`  (e.g. got 7418208fd9721177 want 07ca5aa31fce06ef)
- **MISMATCH** `fma` on `ivybridge` (10): `_mm256_fmadd_ps`, `_mm256_fmsub_ps`, `_mm256_fnmadd_ps`, `_mm256_fnmsub_ps`, `_mm_fmadd_ps`, `_mm_fmsub_ps`, `_mm_fnmadd_ps`, `_mm_fnmadd_sd`, `_mm_fnmsub_ps`, `_mm_fnmsub_sd`  (e.g. got 7418208fd9721177 want 07ca5aa31fce06ef)
- **MISMATCH** `fma` on `pentium-m` (6): `_mm256_fmadd_ps`, `_mm256_fmsub_ps`, `_mm256_fnmadd_ps`, `_mm256_fnmsub_ps`, `_mm_fnmadd_sd`, `_mm_fnmsub_sd`  (e.g. got fa638246d4ec6e6f want 07ca5aa31fce06ef)
- **LLC-ERROR** `avx512bw` on `core2` (41): `_mm256_cmpneq_epu16_mask`, `_mm256_cmpneq_epu8_mask`, `_mm256_loadu_epi8`, `_mm256_mask_cmpneq_epu16_mask`, `_mm256_mask_cmpneq_epu8_mask`, `_mm256_mask_loadu_epi16`, `_mm256_mask_loadu_epi8`, `_mm256_mask_srli_epi16`, `_mm256_mask_storeu_epi16`, `_mm256_mask_storeu_epi8`, `_mm256_maskz_loadu_epi16`, `_mm256_maskz_loadu_epi8`, `_mm256_storeu_epi8`, `_mm512_cmpneq_epu16_mask`, `_mm512_cmpneq_epu8_mask`, `_mm512_loadu_epi8`, `_mm512_mask_cmpneq_epu16_mask`, `_mm512_mask_cmpneq_epu8_mask`, `_mm512_mask_loadu_epi16`, `_mm512_mask_loadu_epi8`, `_mm512_mask_srli_epi16`, `_mm512_mask_storeu_epi16`, `_mm512_mask_storeu_epi8`, `_mm512_maskz_loadu_epi16`, `_mm512_maskz_loadu_epi8`, `_mm512_maskz_srli_epi16`, `_mm512_srli_epi16`, `_mm512_storeu_epi8`, `_mm_cmpneq_epu16_mask`, `_mm_cmpneq_epu8_mask`, `_mm_loadu_epi8`, `_mm_mask_cmpneq_epu16_mask`, `_mm_mask_cmpneq_epu8_mask`, `_mm_mask_loadu_epi16`, `_mm_mask_loadu_epi8`, `_mm_mask_srli_epi16`, `_mm_mask_storeu_epi16`, `_mm_mask_storeu_epi8`, `_mm_maskz_loadu_epi16`, `_mm_maskz_loadu_epi8`, `_mm_storeu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 4679125)
- **LLC-ERROR** `avx512bw` on `x86-64` (41): `_mm256_cmpneq_epu16_mask`, `_mm256_cmpneq_epu8_mask`, `_mm256_loadu_epi8`, `_mm256_mask_cmpneq_epu16_mask`, `_mm256_mask_cmpneq_epu8_mask`, `_mm256_mask_loadu_epi16`, `_mm256_mask_loadu_epi8`, `_mm256_mask_srli_epi16`, `_mm256_mask_storeu_epi16`, `_mm256_mask_storeu_epi8`, `_mm256_maskz_loadu_epi16`, `_mm256_maskz_loadu_epi8`, `_mm256_storeu_epi8`, `_mm512_cmpneq_epu16_mask`, `_mm512_cmpneq_epu8_mask`, `_mm512_loadu_epi8`, `_mm512_mask_cmpneq_epu16_mask`, `_mm512_mask_cmpneq_epu8_mask`, `_mm512_mask_loadu_epi16`, `_mm512_mask_loadu_epi8`, `_mm512_mask_srli_epi16`, `_mm512_mask_storeu_epi16`, `_mm512_mask_storeu_epi8`, `_mm512_maskz_loadu_epi16`, `_mm512_maskz_loadu_epi8`, `_mm512_maskz_srli_epi16`, `_mm512_srli_epi16`, `_mm512_storeu_epi8`, `_mm_cmpneq_epu16_mask`, `_mm_cmpneq_epu8_mask`, `_mm_loadu_epi8`, `_mm_mask_cmpneq_epu16_mask`, `_mm_mask_cmpneq_epu8_mask`, `_mm_mask_loadu_epi16`, `_mm_mask_loadu_epi8`, `_mm_mask_srli_epi16`, `_mm_mask_storeu_epi16`, `_mm_mask_storeu_epi8`, `_mm_maskz_loadu_epi16`, `_mm_maskz_loadu_epi8`, `_mm_storeu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 4679125)
- **LLC-ERROR** `avx512bw` on `ivybridge` (41): `_mm256_cmpneq_epu16_mask`, `_mm256_cmpneq_epu8_mask`, `_mm256_loadu_epi8`, `_mm256_mask_cmpneq_epu16_mask`, `_mm256_mask_cmpneq_epu8_mask`, `_mm256_mask_loadu_epi16`, `_mm256_mask_loadu_epi8`, `_mm256_mask_srli_epi16`, `_mm256_mask_storeu_epi16`, `_mm256_mask_storeu_epi8`, `_mm256_maskz_loadu_epi16`, `_mm256_maskz_loadu_epi8`, `_mm256_storeu_epi8`, `_mm512_cmpneq_epu16_mask`, `_mm512_cmpneq_epu8_mask`, `_mm512_loadu_epi8`, `_mm512_mask_cmpneq_epu16_mask`, `_mm512_mask_cmpneq_epu8_mask`, `_mm512_mask_loadu_epi16`, `_mm512_mask_loadu_epi8`, `_mm512_mask_srli_epi16`, `_mm512_mask_storeu_epi16`, `_mm512_mask_storeu_epi8`, `_mm512_maskz_loadu_epi16`, `_mm512_maskz_loadu_epi8`, `_mm512_maskz_srli_epi16`, `_mm512_srli_epi16`, `_mm512_storeu_epi8`, `_mm_cmpneq_epu16_mask`, `_mm_cmpneq_epu8_mask`, `_mm_loadu_epi8`, `_mm_mask_cmpneq_epu16_mask`, `_mm_mask_cmpneq_epu8_mask`, `_mm_mask_loadu_epi16`, `_mm_mask_loadu_epi8`, `_mm_mask_srli_epi16`, `_mm_mask_storeu_epi16`, `_mm_mask_storeu_epi8`, `_mm_maskz_loadu_epi16`, `_mm_maskz_loadu_epi8`, `_mm_storeu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 4679125)
- **LLC-ERROR** `avx512bw` on `haswell` (41): `_mm256_cmpneq_epu16_mask`, `_mm256_cmpneq_epu8_mask`, `_mm256_loadu_epi8`, `_mm256_mask_cmpneq_epu16_mask`, `_mm256_mask_cmpneq_epu8_mask`, `_mm256_mask_loadu_epi16`, `_mm256_mask_loadu_epi8`, `_mm256_mask_srli_epi16`, `_mm256_mask_storeu_epi16`, `_mm256_mask_storeu_epi8`, `_mm256_maskz_loadu_epi16`, `_mm256_maskz_loadu_epi8`, `_mm256_storeu_epi8`, `_mm512_cmpneq_epu16_mask`, `_mm512_cmpneq_epu8_mask`, `_mm512_loadu_epi8`, `_mm512_mask_cmpneq_epu16_mask`, `_mm512_mask_cmpneq_epu8_mask`, `_mm512_mask_loadu_epi16`, `_mm512_mask_loadu_epi8`, `_mm512_mask_srli_epi16`, `_mm512_mask_storeu_epi16`, `_mm512_mask_storeu_epi8`, `_mm512_maskz_loadu_epi16`, `_mm512_maskz_loadu_epi8`, `_mm512_maskz_srli_epi16`, `_mm512_srli_epi16`, `_mm512_storeu_epi8`, `_mm_cmpneq_epu16_mask`, `_mm_cmpneq_epu8_mask`, `_mm_loadu_epi8`, `_mm_mask_cmpneq_epu16_mask`, `_mm_mask_cmpneq_epu8_mask`, `_mm_mask_loadu_epi16`, `_mm_mask_loadu_epi8`, `_mm_mask_srli_epi16`, `_mm_mask_storeu_epi16`, `_mm_mask_storeu_epi8`, `_mm_maskz_loadu_epi16`, `_mm_maskz_loadu_epi8`, `_mm_storeu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 4679125)
- **LLC-ERROR** `avx512bw` on `pentium-m` (41): `_mm256_cmpneq_epu16_mask`, `_mm256_cmpneq_epu8_mask`, `_mm256_loadu_epi8`, `_mm256_mask_cmpneq_epu16_mask`, `_mm256_mask_cmpneq_epu8_mask`, `_mm256_mask_loadu_epi16`, `_mm256_mask_loadu_epi8`, `_mm256_mask_srli_epi16`, `_mm256_mask_storeu_epi16`, `_mm256_mask_storeu_epi8`, `_mm256_maskz_loadu_epi16`, `_mm256_maskz_loadu_epi8`, `_mm256_storeu_epi8`, `_mm512_cmpneq_epu16_mask`, `_mm512_cmpneq_epu8_mask`, `_mm512_loadu_epi8`, `_mm512_mask_cmpneq_epu16_mask`, `_mm512_mask_cmpneq_epu8_mask`, `_mm512_mask_loadu_epi16`, `_mm512_mask_loadu_epi8`, `_mm512_mask_srli_epi16`, `_mm512_mask_storeu_epi16`, `_mm512_mask_storeu_epi8`, `_mm512_maskz_loadu_epi16`, `_mm512_maskz_loadu_epi8`, `_mm512_maskz_srli_epi16`, `_mm512_srli_epi16`, `_mm512_storeu_epi8`, `_mm_cmpneq_epu16_mask`, `_mm_cmpneq_epu8_mask`, `_mm_loadu_epi8`, `_mm_mask_cmpneq_epu16_mask`, `_mm_mask_cmpneq_epu8_mask`, `_mm_mask_loadu_epi16`, `_mm_mask_loadu_epi8`, `_mm_mask_srli_epi16`, `_mm_mask_storeu_epi16`, `_mm_mask_storeu_epi8`, `_mm_maskz_loadu_epi16`, `_mm_maskz_loadu_epi8`, `_mm_storeu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 4679125)
- **LLC-ERROR** `avx512f` on `core2` (109): `_mm256_load_epi64`, `_mm256_mask_expandloadu_epi32`, `_mm256_mask_expandloadu_epi64`, `_mm256_mask_expandloadu_pd`, `_mm256_mask_expandloadu_ps`, `_mm256_mask_load_epi32`, `_mm256_mask_load_epi64`, `_mm256_mask_load_pd`, `_mm256_mask_load_ps`, `_mm256_mask_loadu_epi32`, `_mm256_mask_loadu_epi64`, `_mm256_mask_loadu_pd`, `_mm256_mask_loadu_ps`, `_mm256_mask_store_epi32`, `_mm256_mask_store_epi64`, `_mm256_mask_store_pd`, `_mm256_mask_store_ps`, `_mm256_mask_storeu_epi32`, `_mm256_mask_storeu_epi64`, `_mm256_mask_storeu_pd`, `_mm256_mask_storeu_ps`, `_mm256_maskz_expandloadu_epi32`, `_mm256_maskz_expandloadu_epi64`, `_mm256_maskz_expandloadu_pd`, `_mm256_maskz_expandloadu_ps`, `_mm256_maskz_load_epi32`, `_mm256_maskz_load_epi64`, `_mm256_maskz_load_pd`, `_mm256_maskz_load_ps`, `_mm256_maskz_loadu_epi32`, `_mm256_maskz_loadu_epi64`, `_mm256_maskz_loadu_pd`, `_mm256_maskz_loadu_ps`, `_mm256_store_epi64`, `_mm256_storeu_epi64`, `_mm512_load_epi64`, `_mm512_load_si512`, `_mm512_loadu_si512`, `_mm512_mask_expandloadu_epi32`, `_mm512_mask_expandloadu_epi64`, `_mm512_mask_expandloadu_pd`, `_mm512_mask_expandloadu_ps`, `_mm512_mask_load_epi32`, `_mm512_mask_load_epi64`, `_mm512_mask_load_pd`, `_mm512_mask_load_ps`, `_mm512_mask_loadu_epi32`, `_mm512_mask_loadu_epi64`, `_mm512_mask_loadu_pd`, `_mm512_mask_loadu_ps`, `_mm512_mask_store_epi32`, `_mm512_mask_store_epi64`, `_mm512_mask_store_pd`, `_mm512_mask_store_ps`, `_mm512_mask_storeu_epi32`, `_mm512_mask_storeu_epi64`, `_mm512_mask_storeu_pd`, `_mm512_mask_storeu_ps`, `_mm512_maskz_expandloadu_epi32`, `_mm512_maskz_expandloadu_epi64` ...  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 3410405)
- **LLC-ERROR** `avx512f` on `x86-64` (109): `_mm256_load_epi64`, `_mm256_mask_expandloadu_epi32`, `_mm256_mask_expandloadu_epi64`, `_mm256_mask_expandloadu_pd`, `_mm256_mask_expandloadu_ps`, `_mm256_mask_load_epi32`, `_mm256_mask_load_epi64`, `_mm256_mask_load_pd`, `_mm256_mask_load_ps`, `_mm256_mask_loadu_epi32`, `_mm256_mask_loadu_epi64`, `_mm256_mask_loadu_pd`, `_mm256_mask_loadu_ps`, `_mm256_mask_store_epi32`, `_mm256_mask_store_epi64`, `_mm256_mask_store_pd`, `_mm256_mask_store_ps`, `_mm256_mask_storeu_epi32`, `_mm256_mask_storeu_epi64`, `_mm256_mask_storeu_pd`, `_mm256_mask_storeu_ps`, `_mm256_maskz_expandloadu_epi32`, `_mm256_maskz_expandloadu_epi64`, `_mm256_maskz_expandloadu_pd`, `_mm256_maskz_expandloadu_ps`, `_mm256_maskz_load_epi32`, `_mm256_maskz_load_epi64`, `_mm256_maskz_load_pd`, `_mm256_maskz_load_ps`, `_mm256_maskz_loadu_epi32`, `_mm256_maskz_loadu_epi64`, `_mm256_maskz_loadu_pd`, `_mm256_maskz_loadu_ps`, `_mm256_store_epi64`, `_mm256_storeu_epi64`, `_mm512_load_epi64`, `_mm512_load_si512`, `_mm512_loadu_si512`, `_mm512_mask_expandloadu_epi32`, `_mm512_mask_expandloadu_epi64`, `_mm512_mask_expandloadu_pd`, `_mm512_mask_expandloadu_ps`, `_mm512_mask_load_epi32`, `_mm512_mask_load_epi64`, `_mm512_mask_load_pd`, `_mm512_mask_load_ps`, `_mm512_mask_loadu_epi32`, `_mm512_mask_loadu_epi64`, `_mm512_mask_loadu_pd`, `_mm512_mask_loadu_ps`, `_mm512_mask_store_epi32`, `_mm512_mask_store_epi64`, `_mm512_mask_store_pd`, `_mm512_mask_store_ps`, `_mm512_mask_storeu_epi32`, `_mm512_mask_storeu_epi64`, `_mm512_mask_storeu_pd`, `_mm512_mask_storeu_ps`, `_mm512_maskz_expandloadu_epi32`, `_mm512_maskz_expandloadu_epi64` ...  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 3410405)
- **LLC-ERROR** `avx512f` on `ivybridge` (109): `_mm256_load_epi64`, `_mm256_mask_expandloadu_epi32`, `_mm256_mask_expandloadu_epi64`, `_mm256_mask_expandloadu_pd`, `_mm256_mask_expandloadu_ps`, `_mm256_mask_load_epi32`, `_mm256_mask_load_epi64`, `_mm256_mask_load_pd`, `_mm256_mask_load_ps`, `_mm256_mask_loadu_epi32`, `_mm256_mask_loadu_epi64`, `_mm256_mask_loadu_pd`, `_mm256_mask_loadu_ps`, `_mm256_mask_store_epi32`, `_mm256_mask_store_epi64`, `_mm256_mask_store_pd`, `_mm256_mask_store_ps`, `_mm256_mask_storeu_epi32`, `_mm256_mask_storeu_epi64`, `_mm256_mask_storeu_pd`, `_mm256_mask_storeu_ps`, `_mm256_maskz_expandloadu_epi32`, `_mm256_maskz_expandloadu_epi64`, `_mm256_maskz_expandloadu_pd`, `_mm256_maskz_expandloadu_ps`, `_mm256_maskz_load_epi32`, `_mm256_maskz_load_epi64`, `_mm256_maskz_load_pd`, `_mm256_maskz_load_ps`, `_mm256_maskz_loadu_epi32`, `_mm256_maskz_loadu_epi64`, `_mm256_maskz_loadu_pd`, `_mm256_maskz_loadu_ps`, `_mm256_store_epi64`, `_mm256_storeu_epi64`, `_mm512_load_epi64`, `_mm512_load_si512`, `_mm512_loadu_si512`, `_mm512_mask_expandloadu_epi32`, `_mm512_mask_expandloadu_epi64`, `_mm512_mask_expandloadu_pd`, `_mm512_mask_expandloadu_ps`, `_mm512_mask_load_epi32`, `_mm512_mask_load_epi64`, `_mm512_mask_load_pd`, `_mm512_mask_load_ps`, `_mm512_mask_loadu_epi32`, `_mm512_mask_loadu_epi64`, `_mm512_mask_loadu_pd`, `_mm512_mask_loadu_ps`, `_mm512_mask_store_epi32`, `_mm512_mask_store_epi64`, `_mm512_mask_store_pd`, `_mm512_mask_store_ps`, `_mm512_mask_storeu_epi32`, `_mm512_mask_storeu_epi64`, `_mm512_mask_storeu_pd`, `_mm512_mask_storeu_ps`, `_mm512_maskz_expandloadu_epi32`, `_mm512_maskz_expandloadu_epi64` ...  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 3410405)
- **LLC-ERROR** `avx512f` on `haswell` (109): `_mm256_load_epi64`, `_mm256_mask_expandloadu_epi32`, `_mm256_mask_expandloadu_epi64`, `_mm256_mask_expandloadu_pd`, `_mm256_mask_expandloadu_ps`, `_mm256_mask_load_epi32`, `_mm256_mask_load_epi64`, `_mm256_mask_load_pd`, `_mm256_mask_load_ps`, `_mm256_mask_loadu_epi32`, `_mm256_mask_loadu_epi64`, `_mm256_mask_loadu_pd`, `_mm256_mask_loadu_ps`, `_mm256_mask_store_epi32`, `_mm256_mask_store_epi64`, `_mm256_mask_store_pd`, `_mm256_mask_store_ps`, `_mm256_mask_storeu_epi32`, `_mm256_mask_storeu_epi64`, `_mm256_mask_storeu_pd`, `_mm256_mask_storeu_ps`, `_mm256_maskz_expandloadu_epi32`, `_mm256_maskz_expandloadu_epi64`, `_mm256_maskz_expandloadu_pd`, `_mm256_maskz_expandloadu_ps`, `_mm256_maskz_load_epi32`, `_mm256_maskz_load_epi64`, `_mm256_maskz_load_pd`, `_mm256_maskz_load_ps`, `_mm256_maskz_loadu_epi32`, `_mm256_maskz_loadu_epi64`, `_mm256_maskz_loadu_pd`, `_mm256_maskz_loadu_ps`, `_mm256_store_epi64`, `_mm256_storeu_epi64`, `_mm512_load_epi64`, `_mm512_load_si512`, `_mm512_loadu_si512`, `_mm512_mask_expandloadu_epi32`, `_mm512_mask_expandloadu_epi64`, `_mm512_mask_expandloadu_pd`, `_mm512_mask_expandloadu_ps`, `_mm512_mask_load_epi32`, `_mm512_mask_load_epi64`, `_mm512_mask_load_pd`, `_mm512_mask_load_ps`, `_mm512_mask_loadu_epi32`, `_mm512_mask_loadu_epi64`, `_mm512_mask_loadu_pd`, `_mm512_mask_loadu_ps`, `_mm512_mask_store_epi32`, `_mm512_mask_store_epi64`, `_mm512_mask_store_pd`, `_mm512_mask_store_ps`, `_mm512_mask_storeu_epi32`, `_mm512_mask_storeu_epi64`, `_mm512_mask_storeu_pd`, `_mm512_mask_storeu_ps`, `_mm512_maskz_expandloadu_epi32`, `_mm512_maskz_expandloadu_epi64` ...  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 3410405)
- **LLC-ERROR** `avx512f` on `pentium-m` (109): `_mm256_load_epi64`, `_mm256_mask_expandloadu_epi32`, `_mm256_mask_expandloadu_epi64`, `_mm256_mask_expandloadu_pd`, `_mm256_mask_expandloadu_ps`, `_mm256_mask_load_epi32`, `_mm256_mask_load_epi64`, `_mm256_mask_load_pd`, `_mm256_mask_load_ps`, `_mm256_mask_loadu_epi32`, `_mm256_mask_loadu_epi64`, `_mm256_mask_loadu_pd`, `_mm256_mask_loadu_ps`, `_mm256_mask_store_epi32`, `_mm256_mask_store_epi64`, `_mm256_mask_store_pd`, `_mm256_mask_store_ps`, `_mm256_mask_storeu_epi32`, `_mm256_mask_storeu_epi64`, `_mm256_mask_storeu_pd`, `_mm256_mask_storeu_ps`, `_mm256_maskz_expandloadu_epi32`, `_mm256_maskz_expandloadu_epi64`, `_mm256_maskz_expandloadu_pd`, `_mm256_maskz_expandloadu_ps`, `_mm256_maskz_load_epi32`, `_mm256_maskz_load_epi64`, `_mm256_maskz_load_pd`, `_mm256_maskz_load_ps`, `_mm256_maskz_loadu_epi32`, `_mm256_maskz_loadu_epi64`, `_mm256_maskz_loadu_pd`, `_mm256_maskz_loadu_ps`, `_mm256_store_epi64`, `_mm256_storeu_epi64`, `_mm512_load_epi64`, `_mm512_load_si512`, `_mm512_loadu_si512`, `_mm512_mask_expandloadu_epi32`, `_mm512_mask_expandloadu_epi64`, `_mm512_mask_expandloadu_pd`, `_mm512_mask_expandloadu_ps`, `_mm512_mask_load_epi32`, `_mm512_mask_load_epi64`, `_mm512_mask_load_pd`, `_mm512_mask_load_ps`, `_mm512_mask_loadu_epi32`, `_mm512_mask_loadu_epi64`, `_mm512_mask_loadu_pd`, `_mm512_mask_loadu_ps`, `_mm512_mask_store_epi32`, `_mm512_mask_store_epi64`, `_mm512_mask_store_pd`, `_mm512_mask_store_ps`, `_mm512_mask_storeu_epi32`, `_mm512_mask_storeu_epi64`, `_mm512_mask_storeu_pd`, `_mm512_mask_storeu_ps`, `_mm512_maskz_expandloadu_epi32`, `_mm512_maskz_expandloadu_epi64` ...  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 3410405)
- **LLC-ERROR** `avx512vbmi2` on `core2` (12): `_mm256_mask_expandloadu_epi16`, `_mm256_mask_expandloadu_epi8`, `_mm256_maskz_expandloadu_epi16`, `_mm256_maskz_expandloadu_epi8`, `_mm512_mask_expandloadu_epi16`, `_mm512_mask_expandloadu_epi8`, `_mm512_maskz_expandloadu_epi16`, `_mm512_maskz_expandloadu_epi8`, `_mm_mask_expandloadu_epi16`, `_mm_mask_expandloadu_epi8`, `_mm_maskz_expandloadu_epi16`, `_mm_maskz_expandloadu_epi8`  (e.g. error: couldn't allocate output register for constraint 'x' at line 5215376)
- **LLC-ERROR** `avx512vbmi2` on `x86-64` (12): `_mm256_mask_expandloadu_epi16`, `_mm256_mask_expandloadu_epi8`, `_mm256_maskz_expandloadu_epi16`, `_mm256_maskz_expandloadu_epi8`, `_mm512_mask_expandloadu_epi16`, `_mm512_mask_expandloadu_epi8`, `_mm512_maskz_expandloadu_epi16`, `_mm512_maskz_expandloadu_epi8`, `_mm_mask_expandloadu_epi16`, `_mm_mask_expandloadu_epi8`, `_mm_maskz_expandloadu_epi16`, `_mm_maskz_expandloadu_epi8`  (e.g. error: couldn't allocate output register for constraint 'x' at line 5215376)
- **LLC-ERROR** `avx512vbmi2` on `ivybridge` (12): `_mm256_mask_expandloadu_epi16`, `_mm256_mask_expandloadu_epi8`, `_mm256_maskz_expandloadu_epi16`, `_mm256_maskz_expandloadu_epi8`, `_mm512_mask_expandloadu_epi16`, `_mm512_mask_expandloadu_epi8`, `_mm512_maskz_expandloadu_epi16`, `_mm512_maskz_expandloadu_epi8`, `_mm_mask_expandloadu_epi16`, `_mm_mask_expandloadu_epi8`, `_mm_maskz_expandloadu_epi16`, `_mm_maskz_expandloadu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 5215376)
- **LLC-ERROR** `avx512vbmi2` on `haswell` (12): `_mm256_mask_expandloadu_epi16`, `_mm256_mask_expandloadu_epi8`, `_mm256_maskz_expandloadu_epi16`, `_mm256_maskz_expandloadu_epi8`, `_mm512_mask_expandloadu_epi16`, `_mm512_mask_expandloadu_epi8`, `_mm512_maskz_expandloadu_epi16`, `_mm512_maskz_expandloadu_epi8`, `_mm_mask_expandloadu_epi16`, `_mm_mask_expandloadu_epi8`, `_mm_maskz_expandloadu_epi16`, `_mm_maskz_expandloadu_epi8`  (e.g. error: couldn't allocate input reg for constraint 'Yk' at line 5215376)
- **LLC-ERROR** `avx512vbmi2` on `pentium-m` (12): `_mm256_mask_expandloadu_epi16`, `_mm256_mask_expandloadu_epi8`, `_mm256_maskz_expandloadu_epi16`, `_mm256_maskz_expandloadu_epi8`, `_mm512_mask_expandloadu_epi16`, `_mm512_mask_expandloadu_epi8`, `_mm512_maskz_expandloadu_epi16`, `_mm512_maskz_expandloadu_epi8`, `_mm_mask_expandloadu_epi16`, `_mm_mask_expandloadu_epi8`, `_mm_maskz_expandloadu_epi16`, `_mm_maskz_expandloadu_epi8`  (e.g. error: couldn't allocate output register for constraint 'x' at line 5215376)
- **LLC-ERROR** `vpclmulqdq` on `ivybridge` (2): `_mm256_clmulepi64_epi128`, `_mm512_clmulepi64_epi128`  (e.g. #26 0x00005fcd9b691d95 _start (/usr/lib/llvm-18/bin/llc+0x10d95))
- **LLC-ERROR** `vpclmulqdq` on `haswell` (2): `_mm256_clmulepi64_epi128`, `_mm512_clmulepi64_epi128`  (e.g. #26 0x00005c054a7add95 _start (/usr/lib/llvm-18/bin/llc+0x10d95))

### HARDERR and UNSUPPORTED counts per family

Full name lists with the SWARog message are in `lists/`.

| family | core2 hard/unsup | x86-64 hard/unsup | ivybridge hard/unsup | haswell hard/unsup | pentium-m hard/unsup |
|---|---|---|---|---|---|
| aes | 6/0 | 6/0 | 6/0 | 6/0 | 6/0 |
| avx | 0/42 | 0/42 | 0/0 | 0/0 | 0/42 |
| avx512bf16 | 0/24 | 0/24 | 0/24 | 0/24 | 0/24 |
| avx512bitalg | 0/6 | 0/6 | 0/6 | 0/6 | 0/6 |
| avx512bw | 0/130 | 0/130 | 0/130 | 0/130 | 0/130 |
| avx512cd | 0/18 | 0/18 | 0/18 | 0/18 | 0/18 |
| avx512f | 0/1084 | 0/1084 | 0/1070 | 0/1046 | 0/1060 |
| avx512ifma | 0/6 | 0/6 | 0/6 | 0/6 | 0/6 |
| avx512vbmi | 0/30 | 0/30 | 0/30 | 0/30 | 0/30 |
| avx512vbmi2 | 0/24 | 0/24 | 0/24 | 0/24 | 0/24 |
| avx512vnni | 0/36 | 0/36 | 0/36 | 0/36 | 0/36 |
| f16c | 0/2 | 0/2 | 0/0 | 0/0 | 0/2 |
| fma | 0/8 | 0/8 | 0/8 | 0/0 | 0/8 |
| gfni | 0/27 | 0/27 | 0/27 | 0/27 | 0/27 |
| pclmulqdq | 0/1 | 0/1 | 0/0 | 0/0 | 0/1 |
| rdrand | 6/0 | 6/0 | 3/0 | 3/0 | 4/0 |
| rdtsc | 1/0 | 1/0 | 0/0 | 0/0 | 1/0 |
| rtm | 3/0 | 3/0 | 3/0 | 3/0 | 3/0 |
| sha | 0/7 | 0/7 | 0/7 | 0/7 | 0/7 |
| sse3 | 0/0 | 0/5 | 0/0 | 0/0 | 0/5 |
| sse42 | 0/14 | 0/14 | 0/0 | 0/0 | 0/12 |
| sse4a | 0/2 | 0/2 | 0/2 | 0/2 | 0/2 |
| vaes | 8/0 | 8/0 | 8/0 | 8/0 | 8/0 |
| vpclmulqdq | 0/2 | 0/2 | 0/0 | 0/0 | 0/2 |

### Why intrinsics are refused (top SWARog messages, normalised)

- 6456 x UNSUPPORTED: <llvm intrinsic>: target lacks avx512f and no lowering exists
- 168 x UNSUPPORTED: <llvm intrinsic>: target lacks avx and no lowering exists
- 135 x UNSUPPORTED: <llvm intrinsic>: target lacks gfni and no lowering exists
- 128 x UNSUPPORTED: <llvm intrinsic>: target lacks fma and no lowering exists
- 120 x UNSUPPORTED: <llvm intrinsic>: target lacks avx512bf16 and no lowering exists
- 70 x HARDERR: <llvm intrinsic>: target lacks aes; opt-in 'aes-table' (-swarog-allow=aes-table): software AES (table based) is not constant time
- 35 x UNSUPPORTED: <llvm intrinsic>: target lacks sha and no lowering exists
- 20 x UNSUPPORTED: <llvm intrinsic>: pcmpistr: imm8 bit 7 is reserved (mode 0xFF is not implemented)
- 20 x UNSUPPORTED: <llvm intrinsic>: pcmpestr: imm8 bit 7 is reserved (mode 0xFF is not implemented)
- 14 x HARDERR: <llvm intrinsic>: hardware entropy source; a software PRNG would change the security guarantees; never lowered, target lacks rdseed
- 10 x UNSUPPORTED: <llvm intrinsic>: target lacks sse4a and no lowering exists
- 10 x UNSUPPORTED: <llvm intrinsic>: target lacks sse3 and no lowering exists

### Skipped intrinsics (not tested)

- 28: saves machine state; output is machine dependent
- 20: result is undefined by definition
- 20: privileged/system state
- 18: upper bits undefined by definition
- 16: cfg x86_64
- 12: bit offset is unbounded relative to the test buffer (generator limitation)
- 4: unsupported parameter type &f32
- 2: unsupported parameter type &f64
- 2: unsupported parameter type &__m128
- 2: unsupported parameter type &__m128d
- 2: XEND outside a transaction faults (#GP)

