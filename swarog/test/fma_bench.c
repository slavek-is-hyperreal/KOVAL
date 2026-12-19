// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Micro-benchmark of the f32 FMA lowerings on a dot-product loop shaped like ggml's
// ggml_vec_dot_f32 for AVX2 (4 accumulators of 8 lanes, _mm256_fmadd_ps). Build with
// -mavx -mfma and lower for a CPU without FMA; compare the exact integer helper
// (SWAROG_FMA_IMPL=int), round to odd in double (default) and the opt-in fma-unfused.
// Usage: fma_bench [n [reps]]. Prints ns per multiply-add and the result bits.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

__attribute__((noinline)) static float dot(const float *x, const float *y, int n) {
  __m256 s0 = _mm256_setzero_ps(), s1 = s0, s2 = s0, s3 = s0;
  for (int i = 0; i + 32 <= n; i += 32) {
    s0 = _mm256_fmadd_ps(_mm256_loadu_ps(x + i), _mm256_loadu_ps(y + i), s0);
    s1 = _mm256_fmadd_ps(_mm256_loadu_ps(x + i + 8), _mm256_loadu_ps(y + i + 8), s1);
    s2 = _mm256_fmadd_ps(_mm256_loadu_ps(x + i + 16), _mm256_loadu_ps(y + i + 16), s2);
    s3 = _mm256_fmadd_ps(_mm256_loadu_ps(x + i + 24), _mm256_loadu_ps(y + i + 24), s3);
  }
  __m256 s = _mm256_add_ps(_mm256_add_ps(s0, s1), _mm256_add_ps(s2, s3));
  float t[8];
  _mm256_storeu_ps(t, s);
  return ((t[0] + t[1]) + (t[2] + t[3])) + ((t[4] + t[5]) + (t[6] + t[7]));
}

int main(int argc, char **argv) {
  int n = argc > 1 ? atoi(argv[1]) : 4096;
  long reps = argc > 2 ? atol(argv[2]) : 2000;
  float *x = malloc(sizeof(float) * (size_t)n), *y = malloc(sizeof(float) * (size_t)n);
  uint64_t r = 0x9E3779B97F4A7C15ull;
  for (int i = 0; i < n; i++) {
    r ^= r >> 12; r ^= r << 25; r ^= r >> 27;
    x[i] = (float)((int64_t)(r * 0x2545F4914F6CDD1Dull) >> 40) * 0x1p-20f;
    r ^= r >> 12; r ^= r << 25; r ^= r >> 27;
    y[i] = (float)((int64_t)(r * 0x2545F4914F6CDD1Dull) >> 40) * 0x1p-20f;
  }
  float acc = 0;
  uint32_t h = 0;
  struct timespec t0, t1;
  clock_gettime(CLOCK_MONOTONIC, &t0);
  for (long k = 0; k < reps; k++) {
    acc = dot(x, y, n);
    uint32_t u;
    memcpy(&u, &acc, 4);
    h = h * 31u + u;
    x[k % n] += 0x1p-10f; // keep the calls from being merged
  }
  clock_gettime(CLOCK_MONOTONIC, &t1);
  double ns = (double)(t1.tv_sec - t0.tv_sec) * 1e9 + (double)(t1.tv_nsec - t0.tv_nsec);
  printf("n=%d reps=%ld ns_per_fma=%.3f result_hash=%08x\n", n, reps, ns / ((double)n * (double)reps), h);
  return 0;
}
