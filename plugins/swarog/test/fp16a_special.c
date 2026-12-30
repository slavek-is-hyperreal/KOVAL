// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: rndscale, reduce, getexp, getmant, scalef: packed and scalar, masked and
// zero-masked, immediates and roundings, every MXCSR mode; then every half value through each
// unary one with every mode.
#include "fp16a_common.h"

#define M32 (__mmask32)m
#define M16 (__mmask16)m
#define M8 (__mmask8)m
#define IMM(name, op, I)                                                                           \
  VOP(name##512, __m512h, _mm512_##op##_ph(AH, I))                                                 \
  VOP(name##512m, __m512h, _mm512_mask_##op##_ph(CH, M32, AH, I))                                  \
  VOP(name##256z, __m256h, _mm256_maskz_##op##_ph(M16, AY, I))                                     \
  VOP(name##128m, __m128h, _mm_mask_##op##_ph(CX, M8, AX, I))                                      \
  VOP(name##sh, __m128h, _mm_##op##_sh(AX, BX, I))                                                 \
  VOP(name##shm, __m128h, _mm_mask_##op##_sh(CX, M8, AX, BX, I))
// rounding immediates: scale M in bits 7:4, bit 2 MXCSR, bits 1:0 the mode
IMM(rnd0_, roundscale, 0x00) IMM(rnd1_, roundscale, 0x01) IMM(rnd2_, roundscale, 0x32)
IMM(rnd3_, roundscale, 0xF3) IMM(rnd4_, roundscale, 0x04) IMM(rnd5_, roundscale, 0x7C)
IMM(red0_, reduce, 0x00) IMM(red1_, reduce, 0x21) IMM(red2_, reduce, 0x52) IMM(red3_, reduce, 0xF3)
IMM(red4_, reduce, 0x04) IMM(red5_, reduce, 0xAC)
#define GM(name, iv, sc)                                                                           \
  VOP(name##512, __m512h, _mm512_getmant_ph(AH, iv, sc))                                           \
  VOP(name##512m, __m512h, _mm512_mask_getmant_ph(CH, M32, AH, iv, sc))                            \
  VOP(name##256z, __m256h, _mm256_maskz_getmant_ph(M16, AY, iv, sc))                               \
  VOP(name##128m, __m128h, _mm_mask_getmant_ph(CX, M8, AX, iv, sc))                                \
  VOP(name##sh, __m128h, _mm_getmant_sh(AX, BX, iv, sc))                                           \
  VOP(name##shz, __m128h, _mm_maskz_getmant_sh(M8, AX, BX, iv, sc))
GM(man00_, _MM_MANT_NORM_1_2, _MM_MANT_SIGN_src) GM(man11_, _MM_MANT_NORM_p5_2, _MM_MANT_SIGN_zero)
GM(man22_, _MM_MANT_NORM_p5_1, _MM_MANT_SIGN_nan) GM(man30_, _MM_MANT_NORM_p75_1p5, _MM_MANT_SIGN_src)
#define GE(name, expr) VOP(name, __m512h, expr)
VOP(exp512, __m512h, _mm512_getexp_ph(AH))
VOP(exp512m, __m512h, _mm512_mask_getexp_ph(CH, M32, AH))
VOP(exp256z, __m256h, _mm256_maskz_getexp_ph(M16, AY))
VOP(exp128m, __m128h, _mm_mask_getexp_ph(CX, M8, AX))
VOP(expsh, __m128h, _mm_getexp_sh(AX, BX))
VOP(expshm, __m128h, _mm_mask_getexp_sh(CX, M8, AX, BX))
#define SC(t, R)                                                                                   \
  VOP(sc512_##t, __m512h, _mm512_scalef_round_ph(AH, BH, R))                                       \
  VOP(sc512m_##t, __m512h, _mm512_mask_scalef_round_ph(CH, M32, AH, BH, R))                        \
  VOP(scsh_##t, __m128h, _mm_scalef_round_sh(AX, BX, R))                                           \
  VOP(scshz_##t, __m128h, _mm_maskz_scalef_round_sh(M8, AX, BX, R))
SC(cur, 4) SC(rn, 8) SC(rd, 9) SC(ru, 10) SC(rz, 11)
VOP(sc256z, __m256h, _mm256_maskz_scalef_ph(M16, AY, BY))
VOP(sc128m, __m128h, _mm_mask_scalef_ph(CX, M8, AX, BX))

#define O(n) {#n, n, 0}
#define OI(x) O(x##512), O(x##512m), O(x##256z), O(x##128m), O(x##sh), O(x##shm),
#define OG(x) O(x##512), O(x##512m), O(x##256z), O(x##128m), O(x##sh), O(x##shz),
#define OSC(t) O(sc512_##t), O(sc512m_##t), O(scsh_##t), O(scshz_##t),
static const struct opent ops[] = {
    OI(rnd0_) OI(rnd1_) OI(rnd2_) OI(rnd3_) OI(rnd4_) OI(rnd5_) OI(red0_) OI(red1_) OI(red2_) OI(red3_)
    OI(red4_) OI(red5_) OG(man00_) OG(man11_) OG(man22_) OG(man30_) O(exp512), O(exp512m), O(exp256z),
    O(exp128m), O(expsh), O(expshm), OSC(cur) OSC(rn) OSC(rd) OSC(ru) OSC(rz) O(sc256z), O(sc128m)};
static const struct opent all[] = {O(rnd0_512), O(rnd2_512), O(rnd4_512), O(red1_512), O(red3_512),
    O(red4_512), O(man00_512), O(man11_512), O(man22_512), O(man30_512), O(exp512)};
static const uint16_t second[] = {0x0000, 0x8000, 0x3C00, 0xBC00, 0x3800, 0xC000, 0x4900, 0xC900,
    0x4E00, 0xCE00, 0x6000, 0xE000, 0x7C00, 0xFC00, 0x7E00, 0x7D00};

// scalef: exponents that stay near the range, so that results are not mostly zero and infinity
static void prep_sc(V *a, V *b, V *c, int dbl, int it) {
  prep16(a, b, c, dbl, it);
  for (int i = 0; i < 32; i++)
    if (rnd() & 1) {
      _Float16 f = (_Float16)((int)(rnd() % 65) - 32) + (_Float16)(rnd() % 4) * (_Float16)0.25;
      uint16_t u;
      memcpy(&u, &f, 2);
      put16(b, i, u);
    }
}
static void every(const struct opent *o, const char *tag, uint16_t y) {
  for (int m = 0; m < NCSR; m++) {
    uint64_t h = SEED;
    for (uint32_t x = 0; x < 0x10000; x += 32) {
      V a, b, r;
      for (int i = 0; i < 32; i++) {
        put16(&a, i, (uint16_t)(x + i));
        put16(&b, i, y);
      }
      memset(&r, 0, sizeof r);
      _mm_setcsr(csr_of[m]);
      o->f(&a, &b, &a, 0, &r);
      _mm_setcsr(0x1F80);
      h = hbytes(h, &r, 64);
    }
    printf("all%s%s%04x-%s %016llx\n", o->n, tag, y, csr_name[m], (unsigned long long)h);
  }
}

int main(void) {
  run_ops(ops, COUNTOF(ops), 30, prep_sc);
  for (unsigned k = 0; k < COUNTOF(all); k++)
    every(&all[k], "_", 0);
  static const struct opent sc = O(sc512_cur);
  for (unsigned k = 0; k < COUNTOF(second); k++)
    every(&sc, "_", second[k]);
  return 0;
}
