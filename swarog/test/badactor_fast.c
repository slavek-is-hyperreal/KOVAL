// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Compiled with -ffast-math: the instruction behind an intrinsic still sees NaN and the sign of a zero.
// Operands and results go through memory, so nothing is promised about them. (_mm512_cmp_ps_mask is not here:
// clang makes it a plain fcmp with fast-math flags, for a CPU with AVX-512, too.) Group badactor.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#define N1 __attribute__((noinline))
N1 static int cmp_unord(const float *p) { return _mm_cmp_ss_mask(_mm_loadu_ps(p), _mm_loadu_ps(p), _CMP_UNORD_Q); }
N1 static int comi(const float *p, const float *q) {
  return _mm_comi_round_ss(_mm_loadu_ps(p), _mm_loadu_ps(q), _CMP_NEQ_UQ, _MM_FROUND_NO_EXC);
}
N1 static void min256(const float *p, const float *q, float *o) { _mm256_storeu_ps(o, _mm256_min_ps(_mm256_loadu_ps(p), _mm256_loadu_ps(q))); }
N1 static void max256(const float *p, const float *q, float *o) { _mm256_storeu_ps(o, _mm256_max_ps(_mm256_loadu_ps(p), _mm256_loadu_ps(q))); }
N1 static void round256(const float *p, float *o) { _mm256_storeu_ps(o, _mm256_round_ps(_mm256_loadu_ps(p), _MM_FROUND_CUR_DIRECTION)); }
N1 static void ceil128(const float *p, float *o) { _mm_storeu_ps(o, _mm_ceil_ps(_mm_loadu_ps(p))); }
static void show(const char *n, int k, const float *o, int c) {
  uint32_t u[8];
  memcpy(u, o, sizeof u);
  printf("%s_%d ", n, k);
  for (int i = 0; i < c; i++)
    printf("%08x", u[i]);
  printf("\n");
}
int main(void) {
  static const uint32_t E[] = {0x7fc01234, 0x80000000, 0, 0xffc00001, 0x3f000000, 0xbf000000, 0x7f800000, 0xbe99999a, 0x40200000};
  for (int k = 0; k < 9; k++) {
    uint32_t a[16], b[16];
    float p[16], q[16], o[8];
    for (int i = 0; i < 16; i++) {
      a[i] = E[(i + k) % 9];
      b[i] = E[(i * 2 + k * k) % 9];
    }
    memcpy(p, a, sizeof p);
    memcpy(q, b, sizeof q);
    printf("masks_%d %d %d\n", k, cmp_unord(p), comi(p, q));
    min256(p, q, o), show("min", k, o, 8);
    max256(p, q, o), show("max", k, o, 8);
    round256(p, o), show("round", k, o, 8);
    ceil128(p, o), show("ceil", k, o, 4);
  }
  return 0;
}
