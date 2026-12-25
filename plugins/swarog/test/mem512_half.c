// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B mem512: the AVX-512 half conversions (masked, zero-masked, immediates with and without
// "no exceptions"), every MXCSR mode; every half value goes through the conversion to float.
#include "float512_common.h"

#define M16 (__mmask16)m
#define M8 (__mmask8)m
#define A512 IN(__m512, a)
#define S256 IN(__m256i, c)
#define S128 IN(__m128i, c)
// each immediate: 0..3 static rounding, 4 MXCSR, 8 no exceptions
#define PH(I)                                                                                            \
  VOP(ph512_##I, __m256i, _mm512_cvtps_ph(A512, I))                                                      \
  VOP(ph512m_##I, __m256i, _mm512_mask_cvtps_ph(S256, M16, A512, I))                                     \
  VOP(ph512z_##I, __m256i, _mm512_maskz_cvt_roundps_ph(M16, A512, I))                                    \
  VOP(ph256m_##I, __m128i, _mm256_mask_cvtps_ph(S128, M8, IN(__m256, a), I))                             \
  VOP(ph256z_##I, __m128i, _mm256_maskz_cvtps_ph(M8, IN(__m256, a), I))                                  \
  VOP(ph128m_##I, __m128i, _mm_mask_cvtps_ph(S128, M8, IN(__m128, a), I))                                \
  VOP(ph128z_##I, __m128i, _mm_maskz_cvtps_ph(M8, IN(__m128, a), I))
PH(0) PH(1) PH(2) PH(3) PH(4) PH(8) PH(9) PH(10) PH(11) PH(12)
VOP(ps, __m512, _mm512_cvtph_ps(IN(__m256i, a)))
VOP(psm, __m512, _mm512_mask_cvtph_ps(IN(__m512, c), M16, IN(__m256i, a)))
VOP(psz, __m512, _mm512_maskz_cvtph_ps(M16, IN(__m256i, a)))
VOP(psr, __m512, _mm512_cvt_roundph_ps(IN(__m256i, a), _MM_FROUND_NO_EXC))
VOP(psrm, __m512, _mm512_mask_cvt_roundph_ps(IN(__m512, c), M16, IN(__m256i, a), _MM_FROUND_NO_EXC))

#define L(I) {"ph512_" #I, ph512_##I, 0}, {"ph512m_" #I, ph512m_##I, 0}, {"ph512z_" #I, ph512z_##I, 0}, \
  {"ph256m_" #I, ph256m_##I, 0}, {"ph256z_" #I, ph256z_##I, 0}, {"ph128m_" #I, ph128m_##I, 0}, {"ph128z_" #I, ph128z_##I, 0},
static const struct opent ops[] = {L(0) L(1) L(2) L(3) L(4) L(8) L(9) L(10) L(11) L(12)
    {"ps", ps, 0}, {"psm", psm, 0}, {"psz", psz, 0}, {"psr", psr, 0}, {"psrm", psrm, 0}};

int main(void) {
  run_ops(ops, COUNTOF(ops), 300, prep_pair);
  for (int m = 0; m < NCSR; m++) {
    uint64_t h = SEED;
    for (uint32_t x = 0; x < 0x10000; x += 16) {
      V a, o, c;
      memset(&c, 0, sizeof c);
      for (int i = 0; i < 16; i++) {
        uint16_t v = (uint16_t)(x + i);
        memcpy((uint8_t *)&a + 2 * i, &v, 2);
      }
      _mm_setcsr(csr_of[m]);
      ps(&a, &a, &c, 0, &o);
      _mm_setcsr(0x1F80);
      h = hbytes(h, &o, 64);
    }
    printf("allhalf-%s %016llx\n", csr_name[m], (unsigned long long)h);
  }
  return 0;
}
