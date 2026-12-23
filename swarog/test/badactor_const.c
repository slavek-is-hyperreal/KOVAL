// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Rounding in the current direction (immediate bit 2) of CONSTANT operands. The caller sets MXCSR.RC, so
// the result must not be computed at compile time in the default mode. Group badactor.
#include <immintrin.h>
#include <stdio.h>
#define N1 __attribute__((noinline))
N1 static __m128 ps128(void) { return _mm_round_ps(_mm_setr_ps(2.5f, -2.5f, 0.3f, -0.3f), _MM_FROUND_CUR_DIRECTION); }
N1 static __m128d pd128(void) { return _mm_round_pd(_mm_setr_pd(2.5, -0.3), _MM_FROUND_NEARBYINT); }
N1 static __m128 ss(__m128 a) { return _mm_round_ss(a, _mm_set_ss(2.5f), _MM_FROUND_CUR_DIRECTION); }
N1 static __m256 ps256(void) {
  return _mm256_round_ps(_mm256_setr_ps(2.5f, -2.5f, 0.3f, -0.3f, 1.5f, -1.5f, 7, 0.5f), _MM_FROUND_CUR_DIRECTION);
}
static void show(const char *n, int rc, const void *p, int k) {
  const unsigned *u = p;
  printf("%s_rc%d ", n, rc);
  for (int i = 0; i < k; ++i)
    printf("%08x", u[i]);
  printf("\n");
}
int main(void) {
  for (int rc = 0; rc < 4; ++rc) {
    unsigned old = _mm_getcsr();
    _mm_setcsr((old & ~0x6000u) | (unsigned)rc << 13);
    __m128 a = ps128(), c = ss(_mm_set1_ps(9));
    __m128d b = pd128();
    __m256 d = ps256();
    _mm_setcsr(old);
    show("round_ps", rc, &a, 4);
    show("round_pd", rc, &b, 4);
    show("round_ss", rc, &c, 4);
    show("round_ps256", rc, &d, 8);
  }
  return 0;
}
