// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX512-VNNI: vpdpbusd, vpdpbusds, vpdpwssd, vpdpwssds in 128, 256 and 512 bits, plain and masked.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

NI static __m128i f_dpbusd_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbusd_epi32(s, a, b); }
NI static __m128i m_dpbusd_128(__m128i s, unsigned k, __m128i a, __m128i b) { return _mm_mask_dpbusd_epi32(s, k, a, b); }
NI static __m128i z_dpbusd_128(unsigned k, __m128i s, __m128i a, __m128i b) { return _mm_maskz_dpbusd_epi32(k, s, a, b); }
static void t_dpbusd_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbusd_128(s, a, b)); HASH(h, m_dpbusd_128(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusd_128((unsigned)rnd(), s, a, b));
  }
  put("dpbusd_128", h);
}
NI static __m256i f_dpbusd_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbusd_epi32(s, a, b); }
NI static __m256i m_dpbusd_256(__m256i s, unsigned k, __m256i a, __m256i b) { return _mm256_mask_dpbusd_epi32(s, k, a, b); }
NI static __m256i z_dpbusd_256(unsigned k, __m256i s, __m256i a, __m256i b) { return _mm256_maskz_dpbusd_epi32(k, s, a, b); }
static void t_dpbusd_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbusd_256(s, a, b)); HASH(h, m_dpbusd_256(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusd_256((unsigned)rnd(), s, a, b));
  }
  put("dpbusd_256", h);
}
NI static __m512i f_dpbusd_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbusd_epi32(s, a, b); }
NI static __m512i m_dpbusd_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbusd_epi32(s, k, a, b); }
NI static __m512i z_dpbusd_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbusd_epi32(k, s, a, b); }
static void t_dpbusd_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbusd_512(s, a, b)); HASH(h, m_dpbusd_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusd_512((unsigned)rnd(), s, a, b));
  }
  put("dpbusd_512", h);
}
NI static __m128i f_dpbusds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpbusds_epi32(s, a, b); }
NI static __m128i m_dpbusds_128(__m128i s, unsigned k, __m128i a, __m128i b) { return _mm_mask_dpbusds_epi32(s, k, a, b); }
NI static __m128i z_dpbusds_128(unsigned k, __m128i s, __m128i a, __m128i b) { return _mm_maskz_dpbusds_epi32(k, s, a, b); }
static void t_dpbusds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpbusds_128(s, a, b)); HASH(h, m_dpbusds_128(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusds_128((unsigned)rnd(), s, a, b));
  }
  put("dpbusds_128", h);
}
NI static __m256i f_dpbusds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpbusds_epi32(s, a, b); }
NI static __m256i m_dpbusds_256(__m256i s, unsigned k, __m256i a, __m256i b) { return _mm256_mask_dpbusds_epi32(s, k, a, b); }
NI static __m256i z_dpbusds_256(unsigned k, __m256i s, __m256i a, __m256i b) { return _mm256_maskz_dpbusds_epi32(k, s, a, b); }
static void t_dpbusds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpbusds_256(s, a, b)); HASH(h, m_dpbusds_256(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusds_256((unsigned)rnd(), s, a, b));
  }
  put("dpbusds_256", h);
}
NI static __m512i f_dpbusds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbusds_epi32(s, a, b); }
NI static __m512i m_dpbusds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbusds_epi32(s, k, a, b); }
NI static __m512i z_dpbusds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbusds_epi32(k, s, a, b); }
static void t_dpbusds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbusds_512(s, a, b)); HASH(h, m_dpbusds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbusds_512((unsigned)rnd(), s, a, b));
  }
  put("dpbusds_512", h);
}
NI static __m128i f_dpwssd_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwssd_epi32(s, a, b); }
NI static __m128i m_dpwssd_128(__m128i s, unsigned k, __m128i a, __m128i b) { return _mm_mask_dpwssd_epi32(s, k, a, b); }
NI static __m128i z_dpwssd_128(unsigned k, __m128i s, __m128i a, __m128i b) { return _mm_maskz_dpwssd_epi32(k, s, a, b); }
static void t_dpwssd_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwssd_128(s, a, b)); HASH(h, m_dpwssd_128(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssd_128((unsigned)rnd(), s, a, b));
  }
  put("dpwssd_128", h);
}
NI static __m256i f_dpwssd_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwssd_epi32(s, a, b); }
NI static __m256i m_dpwssd_256(__m256i s, unsigned k, __m256i a, __m256i b) { return _mm256_mask_dpwssd_epi32(s, k, a, b); }
NI static __m256i z_dpwssd_256(unsigned k, __m256i s, __m256i a, __m256i b) { return _mm256_maskz_dpwssd_epi32(k, s, a, b); }
static void t_dpwssd_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwssd_256(s, a, b)); HASH(h, m_dpwssd_256(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssd_256((unsigned)rnd(), s, a, b));
  }
  put("dpwssd_256", h);
}
NI static __m512i f_dpwssd_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwssd_epi32(s, a, b); }
NI static __m512i m_dpwssd_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwssd_epi32(s, k, a, b); }
NI static __m512i z_dpwssd_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwssd_epi32(k, s, a, b); }
static void t_dpwssd_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwssd_512(s, a, b)); HASH(h, m_dpwssd_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssd_512((unsigned)rnd(), s, a, b));
  }
  put("dpwssd_512", h);
}
NI static __m128i f_dpwssds_128(__m128i s, __m128i a, __m128i b) { return _mm_dpwssds_epi32(s, a, b); }
NI static __m128i m_dpwssds_128(__m128i s, unsigned k, __m128i a, __m128i b) { return _mm_mask_dpwssds_epi32(s, k, a, b); }
NI static __m128i z_dpwssds_128(unsigned k, __m128i s, __m128i a, __m128i b) { return _mm_maskz_dpwssds_epi32(k, s, a, b); }
static void t_dpwssds_128(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i s = LD128(x,0), a = LD128(y,0), b = LD128(z,0);
    HASH(h, f_dpwssds_128(s, a, b)); HASH(h, m_dpwssds_128(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssds_128((unsigned)rnd(), s, a, b));
  }
  put("dpwssds_128", h);
}
NI static __m256i f_dpwssds_256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwssds_epi32(s, a, b); }
NI static __m256i m_dpwssds_256(__m256i s, unsigned k, __m256i a, __m256i b) { return _mm256_mask_dpwssds_epi32(s, k, a, b); }
NI static __m256i z_dpwssds_256(unsigned k, __m256i s, __m256i a, __m256i b) { return _mm256_maskz_dpwssds_epi32(k, s, a, b); }
static void t_dpwssds_256(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i s = LD256(x,0), a = LD256(y,0), b = LD256(z,0);
    HASH(h, f_dpwssds_256(s, a, b)); HASH(h, m_dpwssds_256(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssds_256((unsigned)rnd(), s, a, b));
  }
  put("dpwssds_256", h);
}
NI static __m512i f_dpwssds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwssds_epi32(s, a, b); }
NI static __m512i m_dpwssds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwssds_epi32(s, k, a, b); }
NI static __m512i z_dpwssds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwssds_epi32(k, s, a, b); }
static void t_dpwssds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwssds_512(s, a, b)); HASH(h, m_dpwssds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwssds_512((unsigned)rnd(), s, a, b));
  }
  put("dpwssds_512", h);
}
int main(void) {
  t_dpbusd_128();
  t_dpbusd_256();
  t_dpbusd_512();
  t_dpbusds_128();
  t_dpbusds_256();
  t_dpbusds_512();
  t_dpwssd_128();
  t_dpwssd_256();
  t_dpwssd_512();
  t_dpwssds_128();
  t_dpwssds_256();
  t_dpwssds_512();
  return 0;
}
