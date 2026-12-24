# Result: llama.cpp built by Koval on an Ivy Bridge desktop (2026-12-17)

## Setup

- **Target and build host:** Intel Core i5-3450 (Ivy Bridge). It has SSE4.2,
  AVX, F16C and SSSE3. It has no AVX2, FMA or BMI2.
- **Source:** upstream llama.cpp, tag `b13418` (`b06819177df7`).
- **Koval build:** through the API (`POST /build`) on the service running as
  `koval`, in a jailed Firecracker microVM with no network, using the C
  plugin and the Debian 13 image (GCC 14.2).
  - The default hardware rules added `-msse3 -mssse3 -msse4.1 -msse4.2
    -mpopcnt -mavx -mf16c -maes -mpclmul -mtune=generic`.
  - `cmake_args`: `-DBUILD_SHARED_LIBS=OFF -DLLAMA_OPENSSL=OFF
    -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF
    -DLLAMA_BUILD_SERVER=OFF -DLLAMA_BUILD_APP=OFF -DGGML_NATIVE=OFF`.
    `SOURCE_DATE_EPOCH` alone would also turn off ggml's `-march=native`.
  - Build time was about 10 minutes (2 vCPUs, 4 GiB).
- **Artifact checks:**
  - 13,342 instruction lines use `ymm`, and none are AVX2, FMA or BMI2 (an
    integer `ymm` op would be AVX2).
  - The binary needs GLIBC 2.38 and GLIBCXX 3.4.32; the host has 2.39 and
    3.4.33.
  - It is statically linked against llama and ggml.
- **Baseline:** the official release `llama-b13418-bin-ubuntu-x64`. It loads
  its runtime-selected `ivybridge` CPU variant (AVX, F16C, SSSE3), built with
  GCC 11.4.
- **Model:** `librepowerai/TriLM-1.5B-TQ2_0`, `TriLM-1.5B-TQ2_0.gguf`, sha256
  `52d0a20c…aad552a`, ternary, 1.52 B parameters.

## Speed

`llama-bench -t 4 -p 64 -n 32 -r 3`, official and Koval interleaved, two
rounds, run while holding the shared measurement lock with other workloads
paused.

| Build | pp64 (tok/s) | tg32 (tok/s) |
|---|---|---|
| Official b13418, ivybridge variant | 9.08 ± 0.17 / 9.08 ± 0.03 | 6.46 ± 0.15 / 6.56 ± 0.10 |
| Koval b13418 | 21.93 ± 0.24 / 21.42 ± 0.84 | 13.31 ± 1.68 / 13.57 ± 1.82 |

Koval was about 2.4× faster on prompt processing and about 2× faster on
generation.

## Correctness

`llama-completion --temp 0 -s 1 -n 48 -t 4` on four prompts gave
byte-identical output from both builds.

## Why it is faster

The TQ2_0 dot product has hand-written kernels only for AVX2 and NEON.
Both builds therefore run the same portable `ggml_vec_dot_tq2_0_q8_K_generic`,
and the difference is how the compiler vectorised it:

| Build | Instructions | `pmaddwd` | `pmulld` | `pmovsx/zx` |
|---|---|---|---|---|
| Official (GCC 11.4) | 148 | 0 | 8 | 24 |
| Koval (GCC 14.2) | 303 | 32 | 0 | 64 |

`pmulld` is slow on Ivy Bridge; `pmaddwd` is not.

The gain comes mostly from building locally with a current compiler. It
does not come from CPU-specific instruction selection; the official
ivybridge variant uses the same ISA level. This is a measured fact, not a
claim about CPU tuning.

## Next

Hand-written SSSE3/AVX kernels for TQ1_0/TQ2_0 (`pmaddubsw`, 128-bit),
the first rung of the SIMD ladder ([ideas/swarog.md](../../ideas/swarog.md)), should go well
beyond what the compiler finds in the generic code.
