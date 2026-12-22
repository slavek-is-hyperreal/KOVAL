// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX512-IFMA: vpmadd52luq and vpmadd52huq in 128, 256 and 512 bits, plain and masked.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

// factors: 52-bit values and their neighbours, always with arbitrary bits 52..63
static V512 gen52(void) {
  static const uint64_t E[8] = {0, 1, (1ull << 52) - 1, (1ull << 52) - 2, 1ull << 51, (1ull << 26) - 1, (1ull << 32) - 1, 1ull << 32};
  V512 v;
  for (int i = 0; i < 8; i++) {
    uint64_t r = rnd();
    v.q[i] = (r & 3) == 0 ? (E[(r >> 2) & 7] | (rnd() << 52)) : rnd();
  }
  return v;
}
#define OPS(W, T, P, K) \
  NI static T lo##W(T a, T b, T c) { return P##_madd52lo_epu64(a, b, c); } \
  NI static T hi##W(T a, T b, T c) { return P##_madd52hi_epu64(a, b, c); } \
  NI static T lom##W(T a, unsigned k, T b, T c) { return P##_mask_madd52lo_epu64(a, (K)k, b, c); } \
  NI static T him##W(T a, unsigned k, T b, T c) { return P##_mask_madd52hi_epu64(a, (K)k, b, c); } \
  NI static T loz##W(unsigned k, T a, T b, T c) { return P##_maskz_madd52lo_epu64((K)k, a, b, c); } \
  NI static T hiz##W(unsigned k, T a, T b, T c) { return P##_maskz_madd52hi_epu64((K)k, a, b, c); }
OPS(128, __m128i, _mm, __mmask8)
OPS(256, __m256i, _mm256, __mmask8)
OPS(512, __m512i, _mm512, __mmask8)
#define RUN(W, T, LOAD) do { \
    uint64_t h[6] = {H0, H0, H0, H0, H0, H0}; \
    for (int i = 0; i < ITERS; i++) { \
      V512 x = gen(), y = gen52(), z = gen52(); \
      T a = LOAD(x), b = LOAD(y), c = LOAD(z); \
      unsigned k = (unsigned)rnd(); \
      HASH(h[0], lo##W(a, b, c)); HASH(h[1], hi##W(a, b, c)); \
      HASH(h[2], lom##W(a, k, b, c)); HASH(h[3], him##W(a, k, b, c)); \
      HASH(h[4], loz##W(k, a, b, c)); HASH(h[5], hiz##W(k, a, b, c)); \
    } \
    put("lo" #W, h[0]); put("hi" #W, h[1]); put("mask_lo" #W, h[2]); put("mask_hi" #W, h[3]); \
    put("maskz_lo" #W, h[4]); put("maskz_hi" #W, h[5]); \
  } while (0)
#define L0_128(v) LD128(v, 0)
#define L0_256(v) LD256(v, 0)
int main(void) {
  RUN(128, __m128i, L0_128);
  RUN(256, __m256i, L0_256);
  RUN(512, __m512i, LD512);
  return 0;
}
