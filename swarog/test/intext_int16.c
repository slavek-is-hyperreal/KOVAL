// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX-VNNI-INT16: the mixed and unsigned word dot products, wrapping and saturating.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

NI static __m128i f_dpwsud_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwsud_epi32(s, a, b); }
static void t_dpwsud_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwsud_128(s, a, b));
  }
  put("dpwsud_128", h);
}
NI static __m256i f_dpwsud_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwsud_epi32(s, a, b); }
static void t_dpwsud_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwsud_256(s, a, b));
  }
  put("dpwsud_256", h);
}
NI static __m128i f_dpwsuds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwsuds_epi32(s, a, b); }
static void t_dpwsuds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwsuds_128(s, a, b));
  }
  put("dpwsuds_128", h);
}
NI static __m256i f_dpwsuds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwsuds_epi32(s, a, b); }
static void t_dpwsuds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwsuds_256(s, a, b));
  }
  put("dpwsuds_256", h);
}
NI static __m128i f_dpwusd_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwusd_epi32(s, a, b); }
static void t_dpwusd_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwusd_128(s, a, b));
  }
  put("dpwusd_128", h);
}
NI static __m256i f_dpwusd_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwusd_epi32(s, a, b); }
static void t_dpwusd_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwusd_256(s, a, b));
  }
  put("dpwusd_256", h);
}
NI static __m128i f_dpwusds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwusds_epi32(s, a, b); }
static void t_dpwusds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwusds_128(s, a, b));
  }
  put("dpwusds_128", h);
}
NI static __m256i f_dpwusds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwusds_epi32(s, a, b); }
static void t_dpwusds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwusds_256(s, a, b));
  }
  put("dpwusds_256", h);
}
NI static __m128i f_dpwuud_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwuud_epi32(s, a, b); }
static void t_dpwuud_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwuud_128(s, a, b));
  }
  put("dpwuud_128", h);
}
NI static __m256i f_dpwuud_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwuud_epi32(s, a, b); }
static void t_dpwuud_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwuud_256(s, a, b));
  }
  put("dpwuud_256", h);
}
NI static __m128i f_dpwuuds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwuuds_epi32(s, a, b); }
static void t_dpwuuds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwuuds_128(s, a, b));
  }
  put("dpwuuds_128", h);
}
NI static __m256i f_dpwuuds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwuuds_epi32(s, a, b); }
static void t_dpwuuds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwuuds_256(s, a, b));
  }
  put("dpwuuds_256", h);
}
int main(void) {
  t_dpwsud_128();
  t_dpwsud_256();
  t_dpwsuds_128();
  t_dpwsuds_256();
  t_dpwusd_128();
  t_dpwusd_256();
  t_dpwusds_128();
  t_dpwusds_256();
  t_dpwuud_128();
  t_dpwuud_256();
  t_dpwuuds_128();
  t_dpwuuds_256();
  return 0;
}
