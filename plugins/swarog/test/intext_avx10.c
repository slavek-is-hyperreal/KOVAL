// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX10.2: the 512-bit forms of the INT8 and INT16 dot products, plain and masked.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

NI static __m512i f_dpbssd_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbssd_epi32(s, a, b); }
NI static __m512i m_dpbssd_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbssd_epi32(s, k, a, b); }
NI static __m512i z_dpbssd_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbssd_epi32(k, s, a, b); }
static void t_dpbssd_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbssd_512(s, a, b)); HASH(h, m_dpbssd_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbssd_512((unsigned)rnd(), s, a, b));
  }
  put("dpbssd_512", h);
}
NI static __m512i f_dpbssds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbssds_epi32(s, a, b); }
NI static __m512i m_dpbssds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbssds_epi32(s, k, a, b); }
NI static __m512i z_dpbssds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbssds_epi32(k, s, a, b); }
static void t_dpbssds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbssds_512(s, a, b)); HASH(h, m_dpbssds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbssds_512((unsigned)rnd(), s, a, b));
  }
  put("dpbssds_512", h);
}
NI static __m512i f_dpbsud_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbsud_epi32(s, a, b); }
NI static __m512i m_dpbsud_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbsud_epi32(s, k, a, b); }
NI static __m512i z_dpbsud_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbsud_epi32(k, s, a, b); }
static void t_dpbsud_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbsud_512(s, a, b)); HASH(h, m_dpbsud_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbsud_512((unsigned)rnd(), s, a, b));
  }
  put("dpbsud_512", h);
}
NI static __m512i f_dpbsuds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbsuds_epi32(s, a, b); }
NI static __m512i m_dpbsuds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbsuds_epi32(s, k, a, b); }
NI static __m512i z_dpbsuds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbsuds_epi32(k, s, a, b); }
static void t_dpbsuds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbsuds_512(s, a, b)); HASH(h, m_dpbsuds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbsuds_512((unsigned)rnd(), s, a, b));
  }
  put("dpbsuds_512", h);
}
NI static __m512i f_dpbuud_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbuud_epi32(s, a, b); }
NI static __m512i m_dpbuud_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbuud_epi32(s, k, a, b); }
NI static __m512i z_dpbuud_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbuud_epi32(k, s, a, b); }
static void t_dpbuud_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbuud_512(s, a, b)); HASH(h, m_dpbuud_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbuud_512((unsigned)rnd(), s, a, b));
  }
  put("dpbuud_512", h);
}
NI static __m512i f_dpbuuds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpbuuds_epi32(s, a, b); }
NI static __m512i m_dpbuuds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpbuuds_epi32(s, k, a, b); }
NI static __m512i z_dpbuuds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpbuuds_epi32(k, s, a, b); }
static void t_dpbuuds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpbuuds_512(s, a, b)); HASH(h, m_dpbuuds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpbuuds_512((unsigned)rnd(), s, a, b));
  }
  put("dpbuuds_512", h);
}
NI static __m512i f_dpwsud_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwsud_epi32(s, a, b); }
NI static __m512i m_dpwsud_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwsud_epi32(s, k, a, b); }
NI static __m512i z_dpwsud_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwsud_epi32(k, s, a, b); }
static void t_dpwsud_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwsud_512(s, a, b)); HASH(h, m_dpwsud_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwsud_512((unsigned)rnd(), s, a, b));
  }
  put("dpwsud_512", h);
}
NI static __m512i f_dpwsuds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwsuds_epi32(s, a, b); }
NI static __m512i m_dpwsuds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwsuds_epi32(s, k, a, b); }
NI static __m512i z_dpwsuds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwsuds_epi32(k, s, a, b); }
static void t_dpwsuds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwsuds_512(s, a, b)); HASH(h, m_dpwsuds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwsuds_512((unsigned)rnd(), s, a, b));
  }
  put("dpwsuds_512", h);
}
NI static __m512i f_dpwusd_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwusd_epi32(s, a, b); }
NI static __m512i m_dpwusd_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwusd_epi32(s, k, a, b); }
NI static __m512i z_dpwusd_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwusd_epi32(k, s, a, b); }
static void t_dpwusd_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwusd_512(s, a, b)); HASH(h, m_dpwusd_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwusd_512((unsigned)rnd(), s, a, b));
  }
  put("dpwusd_512", h);
}
NI static __m512i f_dpwusds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwusds_epi32(s, a, b); }
NI static __m512i m_dpwusds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwusds_epi32(s, k, a, b); }
NI static __m512i z_dpwusds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwusds_epi32(k, s, a, b); }
static void t_dpwusds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwusds_512(s, a, b)); HASH(h, m_dpwusds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwusds_512((unsigned)rnd(), s, a, b));
  }
  put("dpwusds_512", h);
}
NI static __m512i f_dpwuud_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwuud_epi32(s, a, b); }
NI static __m512i m_dpwuud_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwuud_epi32(s, k, a, b); }
NI static __m512i z_dpwuud_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwuud_epi32(k, s, a, b); }
static void t_dpwuud_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwuud_512(s, a, b)); HASH(h, m_dpwuud_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwuud_512((unsigned)rnd(), s, a, b));
  }
  put("dpwuud_512", h);
}
NI static __m512i f_dpwuuds_512(__m512i s, __m512i a, __m512i b) { return _mm512_dpwuuds_epi32(s, a, b); }
NI static __m512i m_dpwuuds_512(__m512i s, unsigned k, __m512i a, __m512i b) { return _mm512_mask_dpwuuds_epi32(s, k, a, b); }
NI static __m512i z_dpwuuds_512(unsigned k, __m512i s, __m512i a, __m512i b) { return _mm512_maskz_dpwuuds_epi32(k, s, a, b); }
static void t_dpwuuds_512(void) {
  uint64_t h = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i s = LD512(x), a = LD512(y), b = LD512(z);
    HASH(h, f_dpwuuds_512(s, a, b)); HASH(h, m_dpwuuds_512(s, (unsigned)rnd(), a, b)); HASH(h, z_dpwuuds_512((unsigned)rnd(), s, a, b));
  }
  put("dpwuuds_512", h);
}
NI static __m512i k512(__m512i a, __m512i b) { return _mm512_sm4key4_epi32(a, b); }
NI static __m512i e512(__m512i a, __m512i b) { return _mm512_sm4rnds4_epi32(a, b); }
static void t_sm4(void) {
  uint64_t h = H0, g = H0;
  for (int i = 0; i < ITERS / 16; i++) {
    V512 x = gen(), y = gen();
    HASH(h, k512(LD512(x), LD512(y)));
    HASH(g, e512(LD512(x), LD512(y)));
  }
  put("sm4key4_512", h);
  put("sm4rnds4_512", g);
}
int main(void) {
  t_dpbssd_512();
  t_dpbssds_512();
  t_dpbsud_512();
  t_dpbsuds_512();
  t_dpbuud_512();
  t_dpbuuds_512();
  t_dpwsud_512();
  t_dpwsuds_512();
  t_dpwusd_512();
  t_dpwusds_512();
  t_dpwuud_512();
  t_dpwuuds_512();
  t_sm4();
  return 0;
}
