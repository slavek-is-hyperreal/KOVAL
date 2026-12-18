# Inventory: x86 intrinsics left in ggml AVX2 code

Measured at stage 1 (2026-12-17); the FMA paragraph and the final instruction counts are superseded, see "Re-measured after the 2026-12 fixes" at the end.

Source: llama.cpp commit `77aef25` (shallow clone), file
`ggml/src/ggml-cpu/arch/x86/quants.c`, compiled with
`clang-18 -O2 -mavx2 -mfma -mf16c -S -emit-llvm`. Without the SWARog pass,
`llc-18 -mcpu=ivybridge` fails on this file ("Cannot select").

Call sites remaining as `llvm.x86.*` intrinsics after clang's front end
(call counts in the IR; `declare` lines excluded):

| Intrinsic | Calls | Needs | SWARog |
|---|---:|---|---|
| llvm.x86.avx2.pmadd.ub.sw | 111 | AVX2 | lowered |
| llvm.x86.avx2.pmadd.wd | 85 | AVX2 | lowered |
| llvm.x86.avx2.psign.b | 40 | AVX2 | lowered |
| llvm.x86.avx2.pavg.b | 16 | AVX2 | lowered |
| llvm.x86.avx2.pshuf.b | 5 | AVX2 | lowered |
| llvm.x86.avx2.gather.d.ps.256 | 4 | AVX2 | lowered (masked.gather) |
| llvm.x86.avx2.packssdw | 4 | AVX2 | lowered |
| llvm.x86.avx2.packsswb | 2 | AVX2 | lowered |
| llvm.x86.avx.cvt.ps2dq.256 | 8 | AVX | lowered only below AVX |
| llvm.x86.avx.round.ps.256 | 8 | AVX | lowered only below AVX |
| llvm.x86.avx.max.ps.256 | 6 | AVX | lowered only below AVX |
| llvm.x86.sse.max.ps / max.ss | 4 / 2 | SSE | legal |
| llvm.x86.ssse3.pshuf.b.128 | 20 | SSSE3 | legal on SSSE3, lowered below |
| llvm.x86.ssse3.phadd.d.128 / w.128 | 2 / 2 | SSSE3 | legal on SSSE3, lowered below |
| llvm.x86.sse2.packuswb.128 | 1 | SSE2 | legal |
| llvm.x86.sse2.pmadd.wd | 2 | SSE2 | legal |
| llvm.x86.vcvtps2ph.128 | 3 | F16C | lowered only below F16C |

Generic IR that is still hardware specific:

* `llvm.fma.v8f32` / `llvm.fma.v4f32` (43) and `llvm.fmuladd.f32` (17): with
  `+fma` these are single-rounded. On targets without FMA, LLVM turns `fma`
  into libm `fmaf` calls (exact, slow). The pass rewrites `fmuladd` to `fma`
  when the source function had `+fma`, so rounding stays identical. In the
  ivybridge object of `quants.c`: 300 `fmaf` call sites, 0 FMA instructions.
  (Superseded: since the 2026-12 fixes the pass lowers `llvm.fma` itself with an
  exact integer helper, so no libm call remains; see the end of this file.)
* `llvm.vector.reduce.add`, `usub.sat`, `fabs`: generic, legalized by LLVM.

Not yet inventoried: other ggml-cpu files (`ops.cpp`, `vec.cpp`,
`llamafile/sgemm.cpp`, `repack.cpp`); `tools/ggml-inventory.sh` does this
once the host is free for a heavier compile.

## Result for the ggml kernels

Per-function instruction counts (whole function body, `objdump`):

| Function | native AVX2 | SWARog ivybridge |
|---|---:|---:|
| ggml_vec_dot_tq2_0_q8_K | 75 | 120 |
| ggml_vec_dot_q4_0_q8_0 | 128 | 236 |
| ggml_vec_dot_q8_0_q8_0 | 98 | 202 |

Whole `quants.c` object: 4032 instructions native AVX2 (953 outside the
Ivy Bridge ISA) versus 7909 through the pass (0 outside). Objects for
`-mcpu=x86-64` (SSE2 only): 16360 instructions, 0 outside SSE2.

## Re-measured after the 2026-12 fixes

Same llama.cpp commit (`77aef25`), same file, front end flags of `tools/ggml-inventory.sh`
(`-O2 -mavx2 -mfma -mf16c -msse4.2 -mbmi2 -S -emit-llvm`). Pipeline: the IR above is run through
`opt -passes='swarog-lower,default<O2>'` with `SWAROG_TARGET_CPU=<cpu>` and `llc -mcpu=<cpu> -O2`;
the native baseline is `llc -mcpu=haswell` on the same IR. Instructions counted with `objdump -d`,
checked with `tools/check-isa.sh` (levels `ivb` and `x86-64`).

| Object | Instructions | Outside the target ISA | `fmaf` call sites |
|---|---:|---:|---:|
| native AVX2 (haswell) | 3953 | 961 (for an Ivy Bridge) | 0 |
| SWARog, stage 4 plugin, ivybridge | 9152 | 0 | 340 |
| SWARog, plugin after the fixes, ivybridge | 10366 | 0 | 0 |
| SWARog, plugin after the fixes, x86-64 (SSE2) | 20970 | 0 | 0 |

So the exact FMA helper costs about 13 percent more instructions on this file than the libm calls
it replaces (and has no libm dependency). These counts do not equal the stage-1 figures above (4032 /
7909 / 16360): the pipeline differs (here the pass runs on already optimized IR and the O2 pipeline
runs again afterwards), so compare only rows of one table. The per-function counts of the first
table have not been re-measured.
