// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// VP2INTERSECT (vp2intersectd, vp2intersectq) in 128, 256 and 512 bits, inputs from small sets.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

static V512 gensmall(void) {
  V512 v;
  uint64_t range = rnd() & 1 ? 7 : 31;
  for (int i = 0; i < 16; i++) v.d[i] = (uint32_t)(rnd() & range);
  return v;
}
static V512 genq(void) {
  V512 v;
  uint64_t range = rnd() & 1 ? 3 : 15;
  for (int i = 0; i < 8; i++) v.q[i] = rnd() & range;
  return v;
}
NI static uint64_t xd128(__m128i a, __m128i b) { __mmask8 k1, k2; _mm_2intersect_epi32(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
NI static uint64_t xq128(__m128i a, __m128i b) { __mmask8 k1, k2; _mm_2intersect_epi64(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
static void t128(void) {
  uint64_t h = H0, g = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 u = gensmall(), v = gensmall(), s = genq(), t = genq();
    HASH(h, xd128(LD128(u,0), LD128(v,0)));
    HASH(g, xq128(LD128(s,0), LD128(t,0)));
  }
  put("intersect_d128", h);
  put("intersect_q128", g);
}
NI static uint64_t xd256(__m256i a, __m256i b) { __mmask8 k1, k2; _mm256_2intersect_epi32(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
NI static uint64_t xq256(__m256i a, __m256i b) { __mmask8 k1, k2; _mm256_2intersect_epi64(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
static void t256(void) {
  uint64_t h = H0, g = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 u = gensmall(), v = gensmall(), s = genq(), t = genq();
    HASH(h, xd256(LD256(u,0), LD256(v,0)));
    HASH(g, xq256(LD256(s,0), LD256(t,0)));
  }
  put("intersect_d256", h);
  put("intersect_q256", g);
}
NI static uint64_t xd512(__m512i a, __m512i b) { __mmask16 k1, k2; _mm512_2intersect_epi32(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
NI static uint64_t xq512(__m512i a, __m512i b) { __mmask8 k1, k2; _mm512_2intersect_epi64(a, b, &k1, &k2); return (uint64_t)k1 | (uint64_t)k2 << 32; }
static void t512(void) {
  uint64_t h = H0, g = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 u = gensmall(), v = gensmall(), s = genq(), t = genq();
    HASH(h, xd512(LD512(u), LD512(v)));
    HASH(g, xq512(LD512(s), LD512(t)));
  }
  put("intersect_d512", h);
  put("intersect_q512", g);
}
int main(void) {
  t128();
  t256();
  t512();
  return 0;
}
