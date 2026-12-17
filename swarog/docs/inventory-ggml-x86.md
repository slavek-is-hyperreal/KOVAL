# Inventory: x86 intrinsics left in ggml AVX2 code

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
