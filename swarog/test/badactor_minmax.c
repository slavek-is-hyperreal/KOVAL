// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// vminps/vmaxps under MXCSR.DAZ read a denormal operand as zero, also with a constant or equal operand.
// Group badactor.
#include <immintrin.h>
#include <stdio.h>
#define N1 __attribute__((noinline))
N1 static __m256 max_same(__m256 a) { return _mm256_max_ps(a, a); }
N1 static __m256 relu(__m256 a) { return _mm256_max_ps(_mm256_setzero_ps(), a); }
N1 static __m256 min_zero(__m256 a) { return _mm256_min_ps(_mm256_setzero_ps(), a); }
N1 static __m256 min_nan(__m256 a) { return _mm256_min_ps(_mm256_castsi256_ps(_mm256_set1_epi32(0x7fc01234)), a); }
static void show(const char *n, __m256 v) {
  unsigned u[8];
  _mm256_storeu_ps((float *)u, v);
  printf("%s ", n);
  for (int i = 0; i < 8; ++i)
    printf("%08x", u[i]);
  printf("\n");
}
int main(void) {
  static const unsigned in[8] = {1, 0x80000001, 0x7fffff, 0x807fffff, 0x3f800000, 0xbf800000, 0x80000000, 0};
  __m256 a = _mm256_loadu_ps((const float *)in);
  unsigned old = _mm_getcsr();
  _mm_setcsr(old | 0x40);
  __m256 r0 = max_same(a), r1 = relu(a), r2 = min_zero(a), r3 = min_nan(a);
  _mm_setcsr(old);
  show("max_same", r0);
  show("relu", r1);
  show("min_zero", r2);
  show("min_nan", r3);
  return 0;
}
