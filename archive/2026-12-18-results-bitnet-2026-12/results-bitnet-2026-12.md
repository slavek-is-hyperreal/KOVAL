# Result: SWARog acceptance test, Microsoft bitnet.cpp on an Ivy Bridge (2026-12-18)

State of 2026-12-19; submodules and CPUID guards (sections 3 and 8) came later: [koval-toml.md](../../docs/koval-toml.md).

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
| 3. Speed | **Measured with light background load (audio/video on core 0)**: `llama-bench -t 3 -p 64 -n 32 -r 5`, pinned with `taskset -c 1-3`. Medians: SWARog acceptance build pp64 3.08 and tg32 0.220 tok/s. Diagnostic no-FMA pair pp64 30.4 and tg32 9.72 tok/s. Stock (garbage) pp64 0.81 and tg32 0.95 tok/s. The two SWARog runs overlapped with other agents' compiles (section 6) |
| 3b. Speed, clean runs of 2026-12-19 | **11.3 tok/s generation** with the opt-in `fma-unfused`, 2.0 with exact FMA, 13.0 with a hand-written SSSE3 kernel (section 6) |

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
pass wrote one report for each of the 283 translation units compiled for the
three targets (the 333 entries in `compile_commands.json` include targets that
were not built). All reports have SWARog 0.5, commit `f63faa7`, LLVM 19.1.7,
target `ivybridge`, and no opt-ins. 14 of them list functions with x86
intrinsics or dropped features.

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

**Measured with light background load (audio/video on core 0).** The owner
approved measuring on three cores while he played YouTube on the fourth. The
video still shares the L3 cache and memory bandwidth with the benchmark.

**Method:**

- Command, for each build:

  ```
  gate.sh && flock host-measurement.lock taskset -c 1-3 \
    llama-bench -m ggml-model-i2_s.gguf -t 3 -p 64 -n 32 -r 5 -o json
  ```

- `llama-bench` does one warm-up run, then 5 timed repetitions. The table
  gives the median and the range (min to max) of the five `samples_ts`.
- Before and after each run, the load average and `ps -eo pcpu,comm
  --sort=-pcpu | head` were recorded. During the runs, top consumers were
  sampled every 20 s.
- Calibration (`-r 1`, `swarog`): pp64 2.63 tok/s, tg32 0.213 tok/s, so one
  repetition takes about 3 min.

| Build | pp64 median (min to max), tok/s | tg32 median (min to max), tok/s | Background besides the video, from the load snapshots |
|---|---|---|---|
| `swarog` (acceptance, exact FMA) | **3.08** (3.03 to 3.10) | **0.220** (0.218 to 0.221) | other agents' `rustc` and `clippy-driver` (about 75 % each) at the start, `gitleaks` and `git` at the end (22:05 to 22:20) |
| `swarog-nofma` (diagnostic) | **30.4** (21.3 to 30.8) | **9.72** (9.29 to 10.12) | `gitleaks` at the start (22:20); quiet during the run |
| `stock` (no AVX2, garbage output) | **0.81** (0.77 to 1.02) | **0.95** (0.91 to 0.95) | quiet: only Firefox/video (22:21 to 22:31) |

**Reading the numbers:**

- **Not a clean run.** The `swarog` and `swarog-nofma` runs overlapped with
  other agents' compiles, so they may understate the speed. The `swarog`
  samples are tight (±1.5 %), which suggests the effect is small, but it was
  not measured.
- **Superseded** by the clean runs of 2026-12-19 below.
- **Effect of exact FMA.** The pair differs only in whether FMA is emulated.
  Exact FMA costs a factor of about 10 in prompt processing and about 44 in
  generation. The no-FMA build generates about 10 times faster than the stock
  scalar path, which also gives garbage.

### Clean runs, 2026-12-19

Same machine, command and cores, quiet machine. Two things changed since the
table above: SWARog's FMA lowerings (`swarog/docs/fixes-2026-12.md`), and the
model graph. This commit builds `bitnet-b1.58` with a SiLU feed-forward block,
but BitNet-b1.58-2B-4T was trained with squared ReLU (BitNet issue #588). With
that one line corrected locally, the same prompts give sensible text ("The
capital of France is Paris").

Interleaved runs (A B C D, five rounds), corrected graph; the variants differ
only in ggml's libraries. Median (min to max), tok/s:

| ggml build | pp64 | tg32 |
|---|---|---|
| SWARog, exact FMA (default) | 20.5 (20.4 to 20.8) | 2.0 (2.0 to 2.0) |
| SWARog, `fma-unfused` with the exact NaN rules (until 2026-12-19) | 26.9 (26.2 to 27.2) | 3.3 (3.3 to 3.3) |
| SWARog, `fma-unfused`, plain multiply and add (current) | 31.3 (29.9 to 31.5) | 11.3 (11.2 to 11.6) |
| Hand-written SSSE3 I2_S kernel, no AVX2 code | 32.6 (30.9 to 33.3) | 13.0 (12.6 to 13.3) |
| Corrected scalar I2_S fallback (separate run) | 8.59 (8.44 to 8.60) | 6.04 (6.02 to 6.06) |

- **The automatic build is now within 4 % (prompt) and 13 % (generation) of the
  hand-written kernel**, with `fma-unfused`. The hand-written variant also uses
  ggml's own AVX code for the F16 output head.
- **Text:** both `fma-unfused` variants, the SSSE3 kernel and the scalar
  fallback give byte-identical text on the 4 prompts (48 tokens, temperature 0).
  Exact FMA gives the same text on 2 of the 4; the first changed token changes
  the rest.
- **Quality:** perplexity on the first 8 x 512 tokens of WikiText-2 is 18.82
  with `fma-unfused` (measured with the variant that kept the NaN rules) and
  18.77 with the SSSE3 kernel. Issue #588 reports 18.79 for the
  full-precision reference on 8 x 512 windows of the same corpus.
- **Uncorrected graph, exact FMA, for comparison with the first table:** pp64
  18.7, tg32 1.84 (was 3.08 and 0.220).
- The stock build still produces only `?`. Correcting the kernel alone is not
  enough on a CPU without AVX2: the multi-token path (`ggml_gemm_i2_i8_s`)
  also passes activation rows where the kernel expects weight rows. Fixes for
  both are proposed upstream (isHuangXin/llama.cpp pull requests 2 and 10).

The comparison with `docs/results-llama-cpp-2026-12.md` (KOVAL llama.cpp
13.4 tok/s, official 6.5 tok/s for tg32) is context only. That was a different
model (TriLM-1.5B in TQ2_0, run through upstream llama.cpp at `-t 4`), not
BitNet 2B-4T in I2_S.

**Earlier indicative numbers** (correctness runs, `llama-completion -t 2`, 64
tokens, busy machine; not authoritative):

- `swarog`: generation 0.11 to 0.13 tok/s.
- `swarog-nofma`: 3.5 to 8.1 tok/s.
- `stock`: 0.58 to 0.60 tok/s.

## 7. Findings for SWARog

1. **No refusal or lowering error** on bitnet.cpp and its llama.cpp fork
   (283 translation units compiled, 14 of them with x86 intrinsics or dropped features), and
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
   - In `llama-bench` (section 6), generation is 0.220 tok/s with exact FMA
     and 9.72 tok/s in the diagnostic pair, where the only difference is that
     FMA is not emulated. That is a factor of about 44, so the lowered I2_S
     kernels are not the bottleneck.
   - A possible design, for the owner to decide: an explicit opt-in
     (`fma-unfused`) that lowers `llvm.fma` to `fmul` + `fadd` with a warning
     per use. It would be inexact, like `aes-table`, so it must not be the
     default.
   - **Follow-up (2026-12-18, SWARog commit 7d2c727).** f32 FMA is now lowered by
     rounding to odd in double, which is still exact
     (`swarog/docs/fixes-2026-12.md`), and `fma-unfused` exists as an opt-in.
     The acceptance build was repeated with that plugin and no opt-in:
     `ggml_vec_dot_f16` has 266 instructions instead of 2,403 (plus the 618 of
     the helper it called), and all 4 outputs are byte-identical to the SDE
     oracle. Generation in those correctness runs was 1.12 to 1.24 tok/s
     (`-t 2`, pinned to cores 1-3), against 0.11 to 0.13 before. **Indicative
     only**, with the caveats of section 6; no `llama-bench` was taken.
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

## Appendix: sha256 of the binaries

Built in the order given in section 1. The builds are not bit-reproducible across machines (no `SOURCE_DATE_EPOCH`, absolute build paths embedded in the binaries), so these hashes identify the tested files rather than predict a rebuild.

`swarog`:

```
87b769535a024dd1d12c4011e10f2104c22ec0d2079798f94e66357dce79614b  llama-completion
d49a46965273f351281e9f300e44a0214197709c506fa3e920711aa1c52e623c  llama-bench
87c52b15ad44ba4f0bdf8fddca5999d39bf9b81e5accd405942559d9b363d29a  llama-cli
4ec724d2d736efc0b94d8336c8b5659ca61a54df09c3538db77c513965e8d5d1  libggml-base.so.0.15.3
f97529c4c61621e1841674b7e4de0bc95a24c00df8dd39130978ad300a0f13dc  libggml-cpu.so.0.15.3
5db7b98c4a30db731d901f4a71449818885cb315d3c53c7479185170643b7895  libggml.so.0.15.3
ca297d274a4aa00348f9d4ce926dcaca53232386bebb6f066af844f8dcce114a  libllama.so.0.0.9918
2a077a41f379f8b7cfcb4e677fc3123762e9dd18968129a9ad1e9af153d20a10  libllama-common.so.0.0.9918
68a82eae6694133d5d8e80b9940a53b4b80878985b86ed5a83e1bc08f333640f  libllama-completion-impl.so
f1f8f66943f4ca500693669d7eacc5c7d97145276230b174e7d51a0e4f531456  libllama-bench-impl.so
7dd46bafd388a928abc3cf811655a3f18011a7a0a653ea710ac82aede3648193  libllama-cli-impl.so
51c779d60378ee94fcbfe7ed9892fe3dba4942b9d1b8d6a1a42e1fd44920c153  libmtmd.so.0.0.9918
```

`avx2`:

```
1dfa1894a260768750d42625a6c309a79fc1f39f5c4f7cb916f0d7a31501a80e  llama-completion
cd598b8acef4c16d656d278d3ca8dcec7e515d472e5c1b6345ff0e5d5b87a1f3  llama-bench
f71fee1a927501c2cfcf6e3980a6ad6916943d7319dc145d5ab961d9ce9fbdd9  llama-cli
a88a3b4be06cdc7e5f247d10b82fa11df2e9287f16d2271141df2046a8f90538  libggml-base.so.0.15.3
f6eb083bc4f5f29b8c2f54cbf773667f12952f6cc0472b5189160c7ccbf3ea1f  libggml-cpu.so.0.15.3
505ef3ccaa2bc391420b20e8854be06066a81d6a3091f4870624c1398774ab47  libggml.so.0.15.3
3f4ff24162b6bd64aa91e5512ae5999ff2921a019597e82beb35ac8b54575e76  libllama.so.0.0.9918
1a66edfa85fcaf99097513400322009a15b9a5ee5c6eb8f279f2e25d52606963  libllama-common.so.0.0.9918
48a649928638ad32aeb292191a9022ec2bbd495f5e3d0944dcd117e78f6cde61  libllama-completion-impl.so
030995fe0de8a42c7db04aa5764e68f09cd5119d291603c8c7c1cf1acc17d2fa  libllama-bench-impl.so
cb590ce9b649b85f466be81df379368cebfcd2b443b4206c3c2df5779f45f9b5  libllama-cli-impl.so
e1507fdba267a03d07c5b5765868d3a7bae5fab02c6c27b7c43cefe0966f1f9f  libmtmd.so.0.0.9918
```

`stock`:

```
167e0881f347d79c050428b4e0b0f777925558c3b779f4b846d026bca717316c  llama-completion
82773d2cb9ee300107d2cb68c8c1950f323540e2a7cb01db6d70cba7681c5863  llama-bench
f13d21c90043a586d520f6f488db723b8285c65299dfe06727d6a28512677cfd  llama-cli
dd2fadf9b23c9e11ec0ee5adfb4527a5988beb68799ba969bed0b8dbb1a2dba8  libggml-base.so.0.15.3
b50ead2d9ff8597348fab0619f4b50519a0648d8db9497e56f7327cdaf659188  libggml-cpu.so.0.15.3
e29559400449d0535951149ef790ea7e06d0580323fda42db8683b7afb36f085  libggml.so.0.15.3
18379710170f2859669dded3b4451f792c7e40fdd8c80c2dbe5806e6a62b6b5e  libllama.so.0.0.9918
873c9f7769b3851f42163e14fcb75127bee3c0ed2a4e3c5eeeb8ff601a651afc  libllama-common.so.0.0.9918
0483346c63b62e3ed6f6c8c932b251121d2b58d69d1459c82f6a58dc25473b51  libllama-completion-impl.so
75f1fa97cf3b5642f936d2d62b277edb9d7bd324399476e61509f89273ef27e5  libllama-bench-impl.so
10788e7f22c2ed4543135c2afd36b276d45955d5db57ad6d710ee18e7203c591  libllama-cli-impl.so
98e002fb533adb7ea7f1d632b41c13e9bd212ffe34770bf5f2d0917bfb508bb2  libmtmd.so.0.0.9918
```

`swarog-nofma`:

```
3eb2aa7226621a6754c6bd5f63e4cdc9b76995340ce634dac33de7d918515903  llama-completion
34c859b68f36d62a00ee1b163f48f13846e67e5d7bb49c2fb2ed57753684266a  llama-bench
c8742bb87aeddf2ce3fce085121cbc18b04d18d09ef5a515747ff12a121fb960  llama-cli
4ec724d2d736efc0b94d8336c8b5659ca61a54df09c3538db77c513965e8d5d1  libggml-base.so.0.15.3
b696eacbf1eee8f24703d0cf63baf2c9e7b399b45ad28f0ce51d2440183bec17  libggml-cpu.so.0.15.3
d3d3f60465f70df07e5e33d3a77f90e62a92381aff63add0bb0761d93698a231  libggml.so.0.15.3
eb09214ea54c9ef50e64e358d6e2cc7fb52e26ada8e2d6c7e8d632149b151a6e  libllama.so.0.0.9918
d073f98557be6d85ed1afd25db23ead3c0f0a4b17da61810a537e9d968c59972  libllama-common.so.0.0.9918
69b8601c90d3c780e9406ae1f7b70fae0a7fd121398146a19c7e80ba54539e32  libllama-completion-impl.so
5b01817dfaa36a382d3d3c1721c0fd1eb81128e7ec44a9b085ace107d6271ff7  libllama-bench-impl.so
647f73f9b684125de2c9549db3acbd39de0f37a0cb3acee3c125867ee23ee905  libllama-cli-impl.so
036917f024d9c1531f67dbd7b78bd74b1fa7afa6bd4c6bc15e98d81a7261c4a9  libmtmd.so.0.0.9918
```

`avx2-nofma`:

```
1bc0becf63994016c82eb55c42c3ed25fa923f5deb796bcd17dd5fe625bfc880  llama-completion
66966e2ab7f0fe261120ba207f44248635ec317dd57887f0238d7629ad99b86c  llama-bench
9553bd6cfb1d39832c4c4eba3974e922da020f671ee3e46830d2e2c921167af9  llama-cli
a88a3b4be06cdc7e5f247d10b82fa11df2e9287f16d2271141df2046a8f90538  libggml-base.so.0.15.3
f62a16f36f51478dc8f52c03406adcfc9cd685920993e7a4459a0c47ac9651c4  libggml-cpu.so.0.15.3
45ddf5f756b5104bf946a28a163a160740f2827283ee91610de7ac662f93b15b  libggml.so.0.15.3
e196381edf480001dcba35e1b7ee945b3864df8fff12a45c4010aea61663c19c  libllama.so.0.0.9918
7dbfd4f6211599ce11fa5578a71c44d038eb3e5a94db252fede45a1301fc2a7d  libllama-common.so.0.0.9918
f42674eff4976ebfdc8dab6fdcf2b3d858606eb316cac6cf91acbf982c3c4b67  libllama-completion-impl.so
46f543ac48dd7847b5f5cfd3c5731404903ea4c6d76085c667bb45c0db95f1b5  libllama-bench-impl.so
f5d685c07fd8e6b4bd02cd0de8280cbf471dd820bc3d8e131993bcd47ecc267a  libllama-cli-impl.so
462beb11f52c3597d70d93da9ba222b061edf4698ceaff159c025fce976371ef  libmtmd.so.0.0.9918
```

Other inputs: `SWARogLower-llvm19.so` `563896e016eff38a4c38e31eb9380d34e1357ade30bed6f72ded481db7a98653`; `fma-unfused-shim.h` (the file used: the code shown in section 1 plus a three-line comment) `f79e214b6a83361f81a400197a874f7aa223a2acbea889e178c421c36c947e0e`; model as in section 1.
