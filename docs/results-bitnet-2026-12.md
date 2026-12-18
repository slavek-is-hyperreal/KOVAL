# Result: SWARog acceptance test, Microsoft bitnet.cpp on an Ivy Bridge (2026-12-18)

This is the acceptance test from `swarog/README.md` (Roadmap, item 6) and
`docs/roadmap.md` (SWARog integration, step 2). Microsoft's bitnet.cpp is
compiled with its AVX2 kernels enabled and lowered by SWARog to Ivy Bridge.
The test checks three things: that the binaries contain only Ivy Bridge
instructions, that the output matches the native AVX2 build run under Intel
SDE, and how fast it runs.

Phase A (built directly with clang and the plugin, outside Koval) was run.
Phase B (the same build through Koval) was not: section 8 explains why, with the
minimal design it would need.

## Summary

| Criterion | Result |
|---|---|
| 1. No instruction outside Ivy Bridge | **PASS** for `llama-completion` and `llama-bench`, including every shared library they load: 0 out-of-target instructions under both `check-isa.sh ivb` and XED `scan-asm` (chip IVYBRIDGE). **Qualified** for `libmtmd` (loaded only by `llama-cli`): 23 `lzcnt` encodings from hand-written inline asm in the vendored miniaudio FLAC decoder. The IR pass cannot see inline asm, and that code runs only after a CPUID check |
| 2. Same text as the AVX2 build under SDE `-hsw` | **PASS**: 4 prompts x 64 tokens at `--temp 0 -s 1`, byte-identical (same sha256) between the SWARog build on the i5 and the AVX2 build under `sde64 -hsw`. No output is garbage. The diagnostic no-FMA pair is also byte-identical on all 4 prompts |
| 2b. Stock build (no AVX2) produces garbage | **Confirmed**: each prompt's 64 new tokens decode to 64 `?` bytes. The cause is a scalar fallback that does not match the I2_S layout (section 5) |
| 3. Speed | **Not yet measured under the protocol.** The machine was in use during this run (desktop video, another compile), so no `llama-bench` was taken under the measurement lock. The indicative timings in section 6 are not authoritative, but the gap they show is large: with exact FMA lowering, generation is about 0.13 tok/s; with FMA not emulated (diagnostic pair), 3.5 to 8 tok/s. The plan for the quiet-window measurement is in section 6 |

## 1. Setup

- **Machine:** Intel Core i5-3450 (Ivy Bridge, 4 cores, no SMT). It has SSE4.2,
  AVX and F16C, and has no AVX2, FMA or BMI. 24 GB RAM, Linux 6.17, glibc 2.39,
  `schedutil` governor.
- **Source:** `microsoft/BitNet` at `0b341e582afbf9e1011f24744b554c96a3477eb5`
  (2026-07-27), with its submodule `3rdparty/llama.cpp` =
  `isHuangXin/llama.cpp` at `390c307752ab78fd8189f359d6954c9ba1be74af` (branch
  `release-bitnet-embedding-0.6b-270m`).
  - `setup_env.py`'s code generation step was run by hand, as setup_env does
    for this model on x86:
    `utils/codegen_tl2.py --model bitnet_b1_58-3B --BM 160,320,320 --BK 96,96,96 --bm 32,32,32`.
    It changes one line of `include/bitnet-lut-kernels.h`. That header is only
    compiled with TL1/TL2 (`src/ggml-bitnet-lut.cpp`), and setup_env always
    passes `-DBITNET_X86_TL2=OFF` on x86, so it is not part of these builds.
  - The codegen script needs only the Python 3.12 standard library. No Python
    packages were installed: the model is the published GGUF, so setup_env's
    conversion step (`gguf-py`, torch and others) is not needed.
  - **I2_S kernels in this commit:** the vec_dot is in the fork's
    `ggml/src/ggml-cpu/quants.c` (`ggml_vec_dot_i2_i8_s_1x1`), the GEMM in
    `ggml-cpu-i2s.c`, and there is a `tinyBLAS_I2S_AVX` in
    `llamafile/sgemm.cpp`. `src/ggml-bitnet-mad.cpp` is not compiled.
- **Model:** `microsoft/bitnet-b1.58-2B-4T-gguf` at Hugging Face revision
  `a1f2f1c765812aa8af3f6eda4a313707064bba15`, file `ggml-model-i2_s.gguf`,
  1,187,801,280 bytes, sha256
  `4221b252fdd5fd25e15847adfeb5ee88886506ba50b8a34548374492884c2162` (equal to
  the server's `X-Linked-ETag`). It has architecture `bitnet-b1.58` with 210
  I2_S tensors, 121 F32 tensors and one F16 tensor: `token_embd`,
  2560 x 128256. The F16 tensor is tied, so it is also the output head.
- **Compiler:** clang 19.1.7, the LLVM release binaries, for every build.
  CMake 3.28.3 and Ninja 1.11.1. `-DCMAKE_BUILD_TYPE=Release`. OpenMP was not
  found (the release binaries ship no libomp), so ggml uses its own thread
  pool in all builds.
- **SWARog:** plugin `SWARogLower-llvm19.so` built from this repository at
  `f63faa7104e756e2fddf4f2e7ea32bfbd0fce37b` (`dev`, SWARog 0.5) against the
  same LLVM 19.1.7, Release, sha256
  `563896e016eff38a4c38e31eb9380d34e1357ade30bed6f72ded481db7a98653`. It was
  loaded through `cc`/`c++` wrappers that add
  `-fpass-plugin=SWARogLower-llvm19.so -Wno-unused-command-line-argument`, as in
  the Koval C image. Environment: `SWAROG_TARGET_CPU=ivybridge` and
  `SWAROG_REPORT=<dir>`, with no opt-ins.
- **Oracle:** Intel SDE 10.17.0 (2026-12-02), `sde64 -hsw --`.

### Builds

Common CMake arguments: `-DBITNET_X86_TL2=OFF -DLLAMA_BUILD_TOOLS=ON
-DLLAMA_BUILD_EXAMPLES=ON -DLLAMA_BUILD_COMMON=ON -DLLAMA_BUILD_SERVER=ON
-DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_TESTS=OFF -DGGML_CCACHE=OFF`. The flags are
setup_env's, plus the last three. The targets are `llama-completion`,
`llama-bench` and `llama-cli`. Shared libraries are on (the default).

| Build | ISA arguments | Extra flags | Compiler | Runs on |
|---|---|---|---|---|
| `stock` | none (`GGML_NATIVE=ON`, so `-march=native`, as setup_env does) | none | clang | i5, natively |
| `avx2` (oracle) | `-DGGML_NATIVE=OFF -DGGML_SSE42=ON -DGGML_AVX=ON -DGGML_AVX2=ON -DGGML_F16C=ON -DGGML_FMA=ON -DGGML_BMI2=OFF`, which gives `-msse4.2 -mf16c -mfma -mavx -mavx2` | `-ffp-contract=off` | clang | SDE `-hsw` |
| `swarog` (acceptance) | same as `avx2` | `-ffp-contract=off` | clang + SWARog, target `ivybridge` | i5, natively |
| `avx2-nofma` (diagnostic) | as `avx2`, but `-DGGML_FMA=OFF` | `-ffp-contract=off -include fma-unfused-shim.h` | clang | SDE `-hsw` |
| `swarog-nofma` (diagnostic) | as `avx2-nofma` | as `avx2-nofma` | clang + SWARog, target `ivybridge` | i5, natively |

Apart from the compiler path, the `avx2` and `swarog` compile commands are
identical in all 333 translation units. The only exceptions are the two
generated files `build-info.cpp` and `ui.cpp`, whose paths contain the build
directory name.

**Why `-mfma` is in the acceptance build.** With `-mavx2` alone, plain clang
already fails, before SWARog is involved:

```
ggml/src/ggml-cpu/arch/x86/quants.c:601: error: always_inline function '_mm256_fmadd_ps'
requires target feature 'fma', but would be inlined into function 'ggml_vec_dot_q1_0_q8_0'
```

ggml's x86 kernels use `_mm256_fmadd_ps` under `#if defined(__AVX2__)`, assuming
that AVX2 implies FMA. There are 29 such uses in `arch/x86/quants.c` and 45 in
`arch/x86/repack.cpp`. This is a property of ggml, not of SWARog. The
acceptance build therefore uses the AVX2+FMA front end (`GGML_AVX2=ON
GGML_FMA=ON`, as on any Haswell), and SWARog lowers both. BMI2 was left off
because it is not needed for AVX2 code in ggml and would only add `pdep`/`pext`
loops.

The diagnostic pair answers a different question: how fast the I2_S path is
when FMA is not emulated. It uses a forced-include shim (below) that maps the
four FMA intrinsics ggml uses to an unfused multiply and add when `__FMA__` is
undefined. This changes rounding, so the pair has its own oracle and is
compared only with itself. No source file was changed.

```c
#if defined(__x86_64__) && !defined(__FMA__)
#include <immintrin.h>
#define _mm256_fmadd_ps(a, b, c)  _mm256_add_ps(_mm256_mul_ps((a), (b)), (c))
#define _mm256_fnmadd_ps(a, b, c) _mm256_sub_ps((c), _mm256_mul_ps((a), (b)))
#define _mm_fmadd_ps(a, b, c)     _mm_add_ps(_mm_mul_ps((a), (b)), (c))
#define _mm_fnmadd_ps(a, b, c)    _mm_sub_ps((c), _mm_mul_ps((a), (b)))
#endif
```

## 2. SWARog during the build

Both SWARog builds compiled every translation unit **without a refusal, hard
error or warning from the pass**: no `swarog:` diagnostic in either log. The
pass wrote 283 module reports for the acceptance build, all with SWARog 0.5,
commit `f63faa7`, LLVM 19.1.7, target `ivybridge`, and no opt-ins.

Acceptance build, aggregated over all modules (`intrinsic: count`):

- **Lowered** (18 distinct intrinsics, 1604 call sites):
  - `avx2.pmadd.ub.sw` 579, `avx2.psrli.w` 228, `avx2.pmadd.wd` 211,
    `avx2.psign.b` 208, `llvm.fma.v8f32` 124, `avx2.pshuf.b` 113, `avx2.permd` 60;
  - `avx2.pslli.w` 18, `avx2.pavg.b` 16, `avx2.pslli.d` 12, `avx2.packssdw` 8,
    `avx2.psrli.q` 8, `avx2.maskload.d` 6, `avx2.permps` 5, `avx2.packsswb` 4;
  - `avx2.psllv.d.256` 2, `avx2.psrlv.q.256` 1, `llvm.fma.v4f32` 1.
- **Native** (the target has them; 25 distinct, 354 sites): SSE2/SSSE3/SSE3,
  AVX float (`avx.round.ps.256`, `avx.max.ps.256`, `avx.cvt.ps2dq.256`, ...)
  and F16C (`vcvtps2ph`).
- **Dropped features:** `avx2` and `fma` were removed from 1752 functions.
- **By source file (lowered sites):**
  - `arch/x86/repack.cpp` 937;
  - `llamafile/sgemm.cpp` 331;
  - `arch/x86/quants.c` 246;
  - `ggml-cpu-i2s.c` 32;
  - `vec.cpp` 21;
  - `ops.cpp` 20;
  - `quants.c` 16 (the I2_S vec_dot);
  - `ggml-cpu.c` 1.
- **The I2_S kernels:**
  - `ggml_vec_dot_i2_i8_s_1x1`, `ggml_gemm_i2_i8_s` and
    `ggml_gemm_i2_i8_s_interleaved` each had 8 `pmadd.ub.sw`, 2 `pmadd.wd`
    and 6 `psrli.w` lowered.
  - Each `tinyBLAS_I2S_AVX::gemm<RM,RN>` had 4, 1 and 3.
  - After lowering, the vec_dot uses 128-bit `vpmaddubsw xmm`. It is 198
    instructions, against 129 for the native AVX2 version, which uses
    `vpmaddubsw ymm`.

The other AVX2 operations in these kernels (`add_epi16`, `and`, loads, ...)
are generic IR in clang 19 and were legalized by LLVM for AVX after the
feature rewrite.

## 3. ISA scans (criterion 1)

Every ELF file produced by the acceptance build was checked with
`swarog/tools/check-isa.sh <file> ivb` (objdump) and with
`swarog/tools/scan-asm.sh bin <file> --cpu ivybridge` (Intel XED from SDE 10.17,
chip IVYBRIDGE).

| File (acceptance build) | sha256 (first 16) | Instructions | check-isa outside ivb | XED outside IVYBRIDGE |
|---|---|---|---|---|
| `llama-completion` | `87b769535a024dd1` | 81 | 0 | 0 |
| `llama-bench` | `d49a46965273f351` | 81 | 0 | 0 |
| `llama-cli` | `87c52b15ad44ba4f` | 81 | 0 | 0 |
| `libggml-base.so.0.15.3` | `4ec724d2d736efc0` | 129,324 | 0 | 0 |
| `libggml-cpu.so.0.15.3` | `f97529c4c61621e1` | 654,398 | 0 | 0 |
| `libggml.so.0.15.3` | `5db7b98c4a30db73` | 4,766 | 0 | 0 |
| `libllama.so.0.0.9918` | `ca297d274a4aa003` | 459,648 | 0 (16 `rep bsf` printed as `tzcnt`, the LLVM idiom) | 0 (same note) |
| `libllama-common.so.0.0.9918` | `2a077a41f379f8b7` | 677,591 | 0 | 0 |
| `libllama-completion-impl.so` | `68a82eae6694133d` | 10,109 | 0 | 0 |
| `libllama-bench-impl.so` | `f1f8f66943f4ca50` | 59,098 | 0 | 0 |
| `libllama-cli-impl.so` | `7dd46bafd388a928` | 381,675 | 0 | 0 |
| `libmtmd.so.0.0.9918` | `51c779d60378ee94` | 196,355 | **23 `lzcnt`** | **23** (`ext=LZCNT`, executes as BSR) |

- `ldd`: `llama-completion` and `llama-bench` load `libllama-*-impl`,
  `libllama-common`, `libllama`, `libggml`, `libggml-cpu`, `libggml-base` and
  the system C/C++ runtime, but not `libmtmd`. Their closure is clean.
- **The `lzcnt` in `libmtmd`:**
  - The 23 encodings are in three functions of miniaudio's FLAC decoder
    (`ma_dr_flac__decode_samples_with_residual__rice__scalar` 20,
    `..._read_and_seek_residual` 2, `..._read_subframe_header` 1).
  - They come from inline asm in `vendor/miniaudio/miniaudio.h`
    (`ma_dr_flac__clz_lzcnt`: `"rep; bsr"`, which encodes as LZCNT).
  - That function is only called when
    `ma_dr_flac__gIsLZCNTSupported` (CPUID leaf 0x80000001, ECX bit 5) is
    true, so on an Ivy Bridge it never runs.
  - `scan-asm.sh src` over the tree finds this site
    (`miniaudio.h:11750: inline-asm x38`). Its other x86 findings are compiler
    barriers (`asm volatile("" ::: "memory")`), CPUID reads in `cpu-feats.cpp`,
    and non-x86 code.
  - This is the documented blind spot of an IR pass, not a lowering bug.
- **For contrast:**
  - `check-isa.sh ivb` on the `avx2` build's `libggml-cpu`: 229,123
    instructions, **15,892 outside Ivy Bridge** (`vpmaddubsw` 1533, `vpaddd`
    1401, `vpmaddwd` 1321, `vpbroadcastd` 1219, ...).
  - The `stock` build's `libggml-cpu`: 204,552 instructions, 0 outside.

The diagnostic `swarog-nofma` build gives the same picture, except that `libggml-cpu` is smaller (237,864 instructions). That file and every other one has 0 instructions outside Ivy Bridge under both tools, apart from the same 23 `lzcnt` in `libmtmd`. Its pass reports list no `llvm.fma` (16 distinct lowered intrinsics, 1478 sites), and `avx2` was dropped from 1754 functions. Its `ggml_vec_dot_f16` is 58 instructions, the size of the native one.

## 4. Correctness (criterion 2)

Command, identical for every run (`llama-completion`):

```
llama-completion -m ggml-model-i2_s.gguf -f <prompt> -n 64 --temp 0 -s 1 -t 2 -c 512 \
  --ignore-eos -no-cnv --no-warmup
```

The `avx2` and `avx2-nofma` builds run under `sde64 -hsw --`, the others natively
on the i5. Prompts (exact bytes, no trailing newline):

1. `The capital of France is`
2. `Write a short story about a robot who learns to paint. Once upon a time`
3. `Explain in simple terms why the sky is blue during the day and red at sunset.`
4. `def fibonacci(n):` + newline + `    """Return the n-th Fibonacci number."""`

"Garbage" is checked mechanically: the output must be valid UTF-8 and must
contain no run of `G` or `?` replacing the generated text.

| Prompt | SWARog (i5) vs `avx2` (SDE) | sha256 of the output | Bytes | Stock (i5) vs `avx2` (SDE) | No-FMA pair: SWARog vs SDE |
|---|---|---|---|---|---|
| 1 | identical | `21bcf926839aef58643c367d7f9facedc3a26375e25a846eeec9dbc1c08604cd` | 298 | different: 64 `?` | identical (`21bcf926...`) |
| 2 | identical | `27ef86ef93c81350f68e1b9543e6e1ccf5e2274093d48353a7649fd1652f9654` | 337 | different: 64 `?` | identical (`27ef86ef...`) |
| 3 | identical | `324fd5043452630fb0454d7e2a73ef560fb7f02ce84b3348eec99cbc9949931a` | 380 | different: 64 `?` | identical (`9da8e44c...`, 352 B) |
| 4 | identical | `3d6f0024a10905d273fe8a1be5d33d4aef2abca9b9c4ace5eb8893bbf85cc898` | 355 | different: 64 `?` | identical (`35eafe97...`, 323 B) |

All SWARog and oracle outputs are valid UTF-8 and contain no `G` or `?` runs.
The stock outputs are the prompt followed by 64 `?` bytes.

Prompts 3 and 4 of the no-FMA pair differ from the FMA pair, as expected:
unfused multiply-add rounds differently, and at `--temp 0` the first changed
token changes the rest. The equality that matters holds inside each pair, with
the same source and flags on both sides.

SWARog acceptance build, full outputs (each starts with the prompt):

Prompt 1:

```text
The capital of France is a small town, and the capital of France is a small town, and the capital of France is a small town, and the capital of France is a small town, and the capital of France is a small town, and the capital of France is a small town, and the capital of France is a small town,
```

Prompt 2:

```text
Write a short story about a robot who learns to paint. Once upon a time, there was a robot who learned to paint.The robot was a robot who learned to paint
Once upon a time, there was a robot who learned to paint
Once upon a time, there was a robot who learned to paint
Once upon a time, there was a robot who learned to paint
Once upon
```

Prompt 3:

```text
Explain in simple terms why the sky is blue during the day and red at sunset. It is blue because it is blue during the day and red at sunset because it is blue during the day and red at sunset because it is blue during the day and red at sunset because it is blue during the day and red at sunset because it is blue during the day and red at sunset because it is blue during the
```

Prompt 4:

```text
def fibonacci(n):
    """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return the n-th Fibonacci number.""" 
     """Return
```


**About the content.** The text is fluent but repetitive and, in prompt 1,
wrong. This is not a SWARog effect, because the SDE oracle gives the same bytes.
This fork builds `bitnet-b1.58` with the same graph as `bitnet`, whose
feed-forward block uses `LLM_FFN_SILU` (`src/models/bitnet.cpp:133`). The model
was trained with squared ReLU (BitNet issues #588 and #602). It was not patched
here, because the test is equivalence of the same source.

## 5. The stock build (no AVX2)

The `stock` build (`-march=native`, which gives AVX but no AVX2) runs without a
crash. After the prompt, each of the four outputs is **64 `?` bytes** (one per
generated token), valid UTF-8 that contains no text.

Unlike the older code described in the issues, this commit does not have empty
kernel bodies. `ggml_vec_dot_i2_i8_s_1x1` has an `#else` scalar fallback, and the
disassembly shows a 62-instruction scalar loop. That fallback is inconsistent
with the rest of the I2_S path:

- **Packing.** The weights are packed in 128-element blocks, with byte `g` of a
  block holding elements `g`, `g+32`, `g+64` and `g+96` (`dequantize_row_i2_s`
  and the AVX2 kernel). The fallback reads element `i` from byte `i/4`, bits
  `6-2*(i%4)`, as if four consecutive elements shared a byte.
- **Sign.** The fallback maps codes to signed `{-1, 0, +1}`. The AVX2 kernel
  multiplies the unsigned codes `{0, 1, 2}` with `maddubs`, and the caller
  subtracts `act_sums` (`ggml-cpu.c:1244`, `(tmp - act_sums) / act_scale *
  scale`), which only makes sense for the unsigned form.

Both are read from the code; neither was tested in isolation. Either alone
would produce wrong logits.

## 6. Speed (criterion 3)

**Status: the protocol measurement is still to do.** During this run the owner
was using the desktop (video in a browser), and another compile ran for part
of the time. So no `llama-bench` was taken, and every number below is
**indicative only**. They come from the correctness runs (`llama-completion`,
`-t 2`, 64 tokens). The SDE oracle runs were concurrent with some of them.

| Build | Prompt eval (tok/s, 6 to 19 tokens) | Generation (tok/s, 63 tokens) | Output |
|---|---|---|---|
| `swarog` (acceptance, exact FMA) | 0.82 / 1.82 / 1.50 / 1.47 | 0.13 / 0.13 / 0.11 / 0.13 | correct |
| `swarog-nofma` (diagnostic) | 16.4 / 11.8 / 19.4 / 12.4 | 3.51 / 4.75 / 8.13 / 5.22 | correct (vs its own oracle) |
| `stock` (no AVX2) | 0.63 / 0.65 / 0.65 / 0.64 | 0.59 / 0.60 / 0.59 / 0.58 | garbage (`?`) |

The comparison with `docs/results-llama-cpp-2026-12.md` (KOVAL llama.cpp
13.4 tok/s, official 6.5 tok/s for tg32) is context only. That was a different
model (TriLM-1.5B in TQ2_0, run through upstream llama.cpp), not BitNet 2B-4T
in I2_S.

**Planned measurement** (quiet window, scheduled by the coordinator with the
owner):

- Command:
  `llama-bench -m ggml-model-i2_s.gguf -t 4 -p 64 -n 32 -r 5 -o json`, run as
  `gate.sh && flock host-measurement.lock llama-bench ...`, for `swarog`,
  `swarog-nofma` and (optional, as a contrast) `stock`.
- Record the load average and `ps -eo pcpu,comm --sort=-pcpu | head` before
  and after each run, and redo any run during which another process used
  noticeable CPU.
- Report the median and spread of the 5 per-repetition samples
  (`samples_ts` in the JSON).
- Expected duration from the indicative rates above, at `-t 4` and per build,
  including llama-bench's warm-up run:
  - `swarog`: pp64 about 40 to 60 s and tg32 about 2.5 to 5 min per
    repetition, so **about 20 to 35 min**;
  - `swarog-nofma`: under 15 s per repetition, so **about 2 min**;
  - `stock`: about 2 to 2.5 min per repetition, so **about 15 min**.
  - Total: about 40 to 55 min, or 25 to 40 min without `stock`.

## 7. Findings for SWARog

1. **No refusal or lowering error** on bitnet.cpp and its llama.cpp fork
   (333 translation units, 283 modules with x86 intrinsics or features), and
   the output is byte-identical to the SDE oracle.
2. **Exact FMA is the cost.**
   - With an AVX2+FMA front end, every `_mm256_fmadd_ps` becomes
     `llvm.fma.v8f32`. SWARog lowers each one to its exact integer
     `swarog.fma.f32` helper, which is correct by design (README, bug 2).
   - On this model the hot one is `ggml_vec_dot_f16`: 2,403 instructions after
     lowering, against 55 native. It computes the 2560 x 128256 F16 output head
     for every token, about 328 M multiply-adds.
   - Other functions with lowered FMA: `ggml_v_expf` (10), `ggml_vec_dot_f32`,
     `ggml_vec_mad_f16/f32`, `simd_gemm_ukernel<...>`, llamafile's `madd`, the
     K-quant and IQ dot products, and the repack GEMMs (`ggml_gemm_q4_K_8x8_q8_K`
     16, ...).
   - In the indicative timings (section 6), generation is about 0.13 tok/s with
     exact FMA, and 3.5 to 8 tok/s in the diagnostic pair, where the only
     difference is that FMA is not emulated. That is a factor of about 30 to 60,
     so the I2_S kernels themselves are not the bottleneck.
   - A possible design, for the owner to decide: an explicit opt-in
     (`fma-unfused`) that lowers `llvm.fma` to `fmul` + `fadd` with a warning
     per use. It would be inexact, like `aes-table`, so it must not be the
     default.
3. **Inline asm** (`libmtmd`, miniaudio) is outside what the pass can see, as
   documented. The binary scans catch it.

## 8. Phase B: through Koval

Not run. These obstacles show from the code, and starting a dev server would
only demonstrate them:

1. **Submodules.**
   - `fetch_source` (`server/src/worker.rs`) runs `git fetch --depth=1
     --no-recurse-submodules` of one ref.
   - bitnet.cpp's `3rdparty/llama.cpp` is a submodule (another repository,
     `isHuangXin/llama.cpp`), so the tree that reaches the VM has an empty
     `3rdparty/llama.cpp`. CMake fails at its `add_subdirectory`.
   - C builds have no fetch phase (the VM has no network), so the guest cannot
     fetch it either.
2. **No local mirror.** `validate_project_url` accepts only `https://`
   (`file://` is refused by design), so a locally flattened copy cannot be
   submitted. A flattened public mirror would need a push, which was out of
   scope.
3. **No pre-build step is needed for I2_S.** The codegen output is not
   compiled with TL2 off (section 1). So the Python step is not an obstacle
   for this model. It would be for TL2.
4. **`on_violation`.** Even with sources, a Koval build of all three targets
   would fail with `KV-B0002` under the default `on_violation = "error"`,
   because of the CPUID-guarded `lzcnt` in `libmtmd` (section 3). This is the
   open "CPUID dispatch" decision in `swarog/docs/koval-integration.md`.
   Building only `llama-completion` and `llama-bench`, or `on_violation =
   "warn"`, avoids it. Koval's `iced-x86` scan would report it the same way
   (`lzcnt` without LZCNT is a violation there too).
5. **Arguments it would take:** `[swarog] enable = true` and `[c] cmake_args`
   with the `avx2` row of the build table, plus `-DBUILD_SHARED_LIBS=OFF`
   (Koval packages top-level executables). The C image's clang 19 plugin is
   the same SWARog source.

**Minimal design for submodules** (not implemented; for the coordinator):

- In the host fetch step, after checking out the ref, read `.gitmodules` and
  the gitlinks of the checked-out tree.
- For each submodule: validate its URL with the same `validate_project_url`
  (https only; relative URLs resolved against the project URL and then
  validated), and fetch exactly the gitlink commit with `--depth=1`
  `--no-recurse-submodules`. Submodules of submodules are refused, or handled
  one level per iteration with a depth limit.
- Apply the same timeout, size limits and `protocol.ext.allow=never`. Refuse
  `update = !command` and other non-checkout update modes.
- Record each submodule path, URL and commit in the job's provenance, and add
  the list of `(path, commit)` pairs to the cache key: the gitlinks are already
  in the parent commit, but an explicit field makes the dependency visible.
- An opt-in in `koval.toml` (`[source] submodules = true`), off by default, so
  existing projects do not start fetching more.

## 9. Reproducing

All work was outside the repository. In outline:

1. Clone with `git clone --recursive https://github.com/microsoft/BitNet.git` and
   check out the commits above. Then run the codegen line from section 1
   (optional for I2_S).
2. Build the plugin: `cmake -S swarog -B build-llvm19
   -DLLVM_DIR=$LLVM19/lib/cmake/llvm -DCMAKE_BUILD_TYPE=Release
   -DSWAROG_COMMIT=<commit>`, then `cmake --build build-llvm19`.
3. Create wrappers `swarog-cc` and `swarog-c++`:
   `exec $LLVM19/bin/clang -fpass-plugin=.../SWARogLower-llvm19.so
   -Wno-unused-command-line-argument "$@"`.
4. Configure with the build table's arguments, plus
   `-DCMAKE_C_COMPILER=swarog-cc -DCMAKE_CXX_COMPILER=swarog-c++`
   and `SWAROG_TARGET_CPU=ivybridge`, then
   `ninja -j2 llama-completion llama-bench llama-cli`.
5. Run `swarog/tools/check-isa.sh <elf> ivb` and
   `SDE_DIR=... swarog/tools/scan-asm.sh bin <elf> --cpu ivybridge`.
6. Use the `llama-completion` command from section 4: natively for the SWARog
   build, and as `sde64 -hsw -- ...` for the `avx2` build.
