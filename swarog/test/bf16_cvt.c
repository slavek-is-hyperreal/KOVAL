// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX512_BF16 conversions: vcvtneps2bf16 and vcvtne2ps2bf16 in 128, 256 and 512 bits, plain,
// merge- and zero-masked, and the scalar _mm_cvtness_sbh, under every MXCSR mode. The native
// instructions on an SDE chip are the oracle (test/groups/bf16.sh).
#include "bf16_common.h"
#define PS128(v, i) _mm_loadu_ps((const float *)(v).d + 4 * (i))
#define PS256(v, i) _mm256_loadu_ps((const float *)(v).d + 8 * (i))
#define PS512(v) _mm512_loadu_ps((const float *)(v).d)
#define BH128(v) (__m128bh)_mm_loadu_si128((const __m128i *)(v).b)
#define BH256(v) (__m256bh)_mm256_loadu_si256((const __m256i *)(v).b)
#define BH512(v) (__m512bh)_mm512_loadu_si512((const void *)(v).b)
NI static __m128bh f_one128(__m128 a) { return _mm_cvtneps_pbh(a); }
NI static __m128bh m_one128(__m128bh s, __mmask8 k, __m128 a) { return _mm_mask_cvtneps_pbh(s, k, a); }
NI static __m128bh z_one128(__mmask8 k, __m128 a) { return _mm_maskz_cvtneps_pbh(k, a); }
NI static __m128bh f_two128(__m128 a, __m128 b) { return _mm_cvtne2ps_pbh(a, b); }
NI static __m128bh m_two128(__m128bh s, __mmask8 k, __m128 a, __m128 b) { return _mm_mask_cvtne2ps_pbh(s, k, a, b); }
NI static __m128bh z_two128(__mmask8 k, __m128 a, __m128 b) { return _mm_maskz_cvtne2ps_pbh(k, a, b); }
static void t_128(void) {
  uint64_t h = H0, hm = H0, hz = H0, g = H0, gm = H0, gz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen32(), y = gen32(), s = gen16();
    __mmask8 k = (__mmask8)rnd(), k2 = (__mmask8)rnd();
    __mmask8 j = (__mmask8)rnd(), j2 = (__mmask8)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_one128(PS128(x, 0)));
      UNDER(MODES[m], hm, m_one128(BH128(s), k, PS128(x, 0)));
      UNDER(MODES[m], hz, z_one128(k2, PS128(x, 0)));
      UNDER(MODES[m], g, f_two128(PS128(x, 0), PS128(y, 0)));
      UNDER(MODES[m], gm, m_two128(BH128(s), j, PS128(x, 0), PS128(y, 0)));
      UNDER(MODES[m], gz, z_two128(j2, PS128(x, 0), PS128(y, 0)));
    }
  }
  put("cvtneps_128", h); put("mask_cvtneps_128", hm); put("maskz_cvtneps_128", hz);
  put("cvtne2ps_128", g); put("mask_cvtne2ps_128", gm); put("maskz_cvtne2ps_128", gz);
}
NI static __m128bh f_one256(__m256 a) { return _mm256_cvtneps_pbh(a); }
NI static __m128bh m_one256(__m128bh s, __mmask8 k, __m256 a) { return _mm256_mask_cvtneps_pbh(s, k, a); }
NI static __m128bh z_one256(__mmask8 k, __m256 a) { return _mm256_maskz_cvtneps_pbh(k, a); }
NI static __m256bh f_two256(__m256 a, __m256 b) { return _mm256_cvtne2ps_pbh(a, b); }
NI static __m256bh m_two256(__m256bh s, __mmask16 k, __m256 a, __m256 b) { return _mm256_mask_cvtne2ps_pbh(s, k, a, b); }
NI static __m256bh z_two256(__mmask16 k, __m256 a, __m256 b) { return _mm256_maskz_cvtne2ps_pbh(k, a, b); }
static void t_256(void) {
  uint64_t h = H0, hm = H0, hz = H0, g = H0, gm = H0, gz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen32(), y = gen32(), s = gen16();
    __mmask8 k = (__mmask8)rnd(), k2 = (__mmask8)rnd();
    __mmask16 j = (__mmask16)rnd(), j2 = (__mmask16)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_one256(PS256(x, 0)));
      UNDER(MODES[m], hm, m_one256(BH128(s), k, PS256(x, 0)));
      UNDER(MODES[m], hz, z_one256(k2, PS256(x, 0)));
      UNDER(MODES[m], g, f_two256(PS256(x, 0), PS256(y, 0)));
      UNDER(MODES[m], gm, m_two256(BH256(s), j, PS256(x, 0), PS256(y, 0)));
      UNDER(MODES[m], gz, z_two256(j2, PS256(x, 0), PS256(y, 0)));
    }
  }
  put("cvtneps_256", h); put("mask_cvtneps_256", hm); put("maskz_cvtneps_256", hz);
  put("cvtne2ps_256", g); put("mask_cvtne2ps_256", gm); put("maskz_cvtne2ps_256", gz);
}
NI static __m256bh f_one512(__m512 a) { return _mm512_cvtneps_pbh(a); }
NI static __m256bh m_one512(__m256bh s, __mmask16 k, __m512 a) { return _mm512_mask_cvtneps_pbh(s, k, a); }
NI static __m256bh z_one512(__mmask16 k, __m512 a) { return _mm512_maskz_cvtneps_pbh(k, a); }
NI static __m512bh f_two512(__m512 a, __m512 b) { return _mm512_cvtne2ps_pbh(a, b); }
NI static __m512bh m_two512(__m512bh s, __mmask32 k, __m512 a, __m512 b) { return _mm512_mask_cvtne2ps_pbh(s, k, a, b); }
NI static __m512bh z_two512(__mmask32 k, __m512 a, __m512 b) { return _mm512_maskz_cvtne2ps_pbh(k, a, b); }
static void t_512(void) {
  uint64_t h = H0, hm = H0, hz = H0, g = H0, gm = H0, gz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 x = gen32(), y = gen32(), s = gen16();
    __mmask16 k = (__mmask16)rnd(), k2 = (__mmask16)rnd();
    __mmask32 j = (__mmask32)rnd(), j2 = (__mmask32)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_one512(PS512(x)));
      UNDER(MODES[m], hm, m_one512(BH256(s), k, PS512(x)));
      UNDER(MODES[m], hz, z_one512(k2, PS512(x)));
      UNDER(MODES[m], g, f_two512(PS512(x), PS512(y)));
      UNDER(MODES[m], gm, m_two512(BH512(s), j, PS512(x), PS512(y)));
      UNDER(MODES[m], gz, z_two512(j2, PS512(x), PS512(y)));
    }
  }
  put("cvtneps_512", h); put("mask_cvtneps_512", hm); put("maskz_cvtneps_512", hz);
  put("cvtne2ps_512", g); put("mask_cvtne2ps_512", gm); put("maskz_cvtne2ps_512", gz);
}
NI static __bf16 f_scalar(float a) { return _mm_cvtness_sbh(a); }
static void t_scalar(void) {
  uint64_t h = H0;
  for (int i = 0; i < 8 * ITERS; i++) {
    uint32_t u = el32();
    float a; memcpy(&a, &u, 4);
    for (int m = 0; m < NMODES; m++) UNDER(MODES[m], h, f_scalar(a));
  }
  put("cvtness_sbh", h);
}
int main(void) {
  t_128(); t_256(); t_512(); t_scalar();
  return 0;
}
