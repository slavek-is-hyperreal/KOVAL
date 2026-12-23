// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Which NaN does this processor's vdpps return when several products are NaN? Prints the payload for every pair of
// NaN positions. Intel does not document the order and processors differ, so the tests ask instead of reading a name.
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
__attribute__((noinline)) static __m256 dp(__m256 a, __m256 b) { return _mm256_dp_ps(a, b, 0xff); }
int main(void) {
  for (int i = 0; i < 4; i++)
    for (int j = 0; j < 4; j++) {
      if (i == j)
        continue;
      unsigned u[8], one = 0x3f800000, r[8];
      for (int k = 0; k < 8; k++)
        u[k] = one;
      for (int l = 0; l < 8; l += 4) {
        u[l + i] = 0x7fc00001;
        u[l + j] = 0x7fc00002;
      }
      __m256 a, b = _mm256_set1_ps(1);
      memcpy(&a, u, sizeof a);
      a = dp(a, b);
      memcpy(r, &a, sizeof r);
      printf("%x%x", r[0] & 3, r[4] & 3);
    }
  printf("\n");
  return 0;
}
