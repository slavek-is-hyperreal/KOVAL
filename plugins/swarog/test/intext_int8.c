// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX-VNNI-INT8: the signed, mixed and unsigned byte dot products, wrapping and saturating.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

NI static __m128i f_dpbssd_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbssd_epi32(s, a, b); }
static void t_dpbssd_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbssd_128(s, a, b));
  }
  put("dpbssd_128", h);
}
NI static __m256i f_dpbssd_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbssd_epi32(s, a, b); }
static void t_dpbssd_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbssd_256(s, a, b));
  }
  put("dpbssd_256", h);
}
NI static __m128i f_dpbssds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbssds_epi32(s, a, b); }
static void t_dpbssds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbssds_128(s, a, b));
  }
  put("dpbssds_128", h);
}
NI static __m256i f_dpbssds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbssds_epi32(s, a, b); }
static void t_dpbssds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbssds_256(s, a, b));
  }
  put("dpbssds_256", h);
}
NI static __m128i f_dpbsud_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbsud_epi32(s, a, b); }
static void t_dpbsud_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbsud_128(s, a, b));
  }
  put("dpbsud_128", h);
}
NI static __m256i f_dpbsud_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbsud_epi32(s, a, b); }
static void t_dpbsud_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbsud_256(s, a, b));
  }
  put("dpbsud_256", h);
}
NI static __m128i f_dpbsuds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbsuds_epi32(s, a, b); }
static void t_dpbsuds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbsuds_128(s, a, b));
  }
  put("dpbsuds_128", h);
}
NI static __m256i f_dpbsuds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbsuds_epi32(s, a, b); }
static void t_dpbsuds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbsuds_256(s, a, b));
  }
  put("dpbsuds_256", h);
}
NI static __m128i f_dpbuud_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbuud_epi32(s, a, b); }
static void t_dpbuud_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbuud_128(s, a, b));
  }
  put("dpbuud_128", h);
}
NI static __m256i f_dpbuud_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbuud_epi32(s, a, b); }
static void t_dpbuud_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbuud_256(s, a, b));
  }
  put("dpbuud_256", h);
}
NI static __m128i f_dpbuuds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbuuds_epi32(s, a, b); }
static void t_dpbuuds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbuuds_128(s, a, b));
  }
  put("dpbuuds_128", h);
}
NI static __m256i f_dpbuuds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbuuds_epi32(s, a, b); }
static void t_dpbuuds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbuuds_256(s, a, b));
  }
  put("dpbuuds_256", h);
}
int main(void) {
  t_dpbssd_128();
  t_dpbssd_256();
  t_dpbssds_128();
  t_dpbssds_256();
  t_dpbsud_128();
  t_dpbsud_256();
  t_dpbsuds_128();
  t_dpbsuds_256();
  t_dpbuud_128();
  t_dpbuud_256();
  t_dpbuuds_128();
  t_dpbuuds_256();
  return 0;
}
