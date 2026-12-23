// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: the fused multiply-add family: fmadd, fmsub, fnmadd, fnmsub, fmaddsub, fmsubadd,
// packed and scalar, mask, mask3 and maskz, embedded rounding, every MXCSR mode. Operands keep clear
// of two NaN factors (the compiler may swap them) and of 0 * infinity + NaN, where Intel SDE is wrong
// (test/fp16a_fmaspecial.c).
#include "fp16a_common.h"

#define M32 (__mmask32)m
#define M16 (__mmask16)m
#define M8 (__mmask8)m
static void prep_fma(V *a, V *b, V *c, int dbl, int it) {
  prep16_1nan(a, b, c, dbl, it);
  for (int i = 0; i < 32; i++) {
    uint16_t x = get16(a, i) & 0x7FFF, y = get16(b, i) & 0x7FFF;
    if (((x == 0x7C00 && !y) || (y == 0x7C00 && !x)) && isnan16(get16(c, i)))
      put16(c, i, 0x3C00);
    // c close to minus the product: cancellation
    if (rnd() % 4 == 0 && !isnan16(get16(a, i)) && !isnan16(get16(b, i))) {
      _Float16 p, q;
      uint16_t u = get16(a, i), v = get16(b, i), w;
      memcpy(&p, &u, 2);
      memcpy(&q, &v, 2);
      float f = (float)p * (float)q;
      _Float16 r = (_Float16)-f;
      memcpy(&w, &r, 2);
      if (!isnan16(w))
        put16(c, i, (uint16_t)(w ^ (rnd() & 1)));
    }
  }
}

#define ROUNDS(F) F(rn, 8) F(rd, 9) F(ru, 10) F(rz, 11)
// the 512-bit packed and the scalar forms of one operation with an embedded rounding (4: none)
#define PACKED(op, t, R)                                                                         \
  VOP(op##512_##t, __m512h, _mm512_##op##_round_ph(AH, BH, CH, R))                               \
  VOP(op##512m_##t, __m512h, _mm512_mask_##op##_round_ph(AH, M32, BH, CH, R))                    \
  VOP(op##512m3_##t, __m512h, _mm512_mask3_##op##_round_ph(AH, BH, CH, M32, R))                  \
  VOP(op##512z_##t, __m512h, _mm512_maskz_##op##_round_ph(M32, AH, BH, CH, R))
#define SCALAR(op, t, R)                                                                         \
  VOP(op##sh_##t, __m128h, _mm_##op##_round_sh(AX, BX, CX, R))                                   \
  VOP(op##shm_##t, __m128h, _mm_mask_##op##_round_sh(AX, M8, BX, CX, R))                         \
  VOP(op##shm3_##t, __m128h, _mm_mask3_##op##_round_sh(AX, BX, CX, M8, R))                       \
  VOP(op##shz_##t, __m128h, _mm_maskz_##op##_round_sh(M8, AX, BX, CX, R))
#define SHORTER(op)                                                                              \
  VOP(op##256, __m256h, _mm256_##op##_ph(AY, BY, CY))                                            \
  VOP(op##256m, __m256h, _mm256_mask_##op##_ph(AY, M16, BY, CY))                                 \
  VOP(op##256m3, __m256h, _mm256_mask3_##op##_ph(AY, BY, CY, M16))                               \
  VOP(op##256z, __m256h, _mm256_maskz_##op##_ph(M16, AY, BY, CY))                                \
  VOP(op##128, __m128h, _mm_##op##_ph(AX, BX, CX))                                               \
  VOP(op##128m, __m128h, _mm_mask_##op##_ph(AX, M8, BX, CX))                                     \
  VOP(op##128m3, __m128h, _mm_mask3_##op##_ph(AX, BX, CX, M8))                                   \
  VOP(op##128z, __m128h, _mm_maskz_##op##_ph(M8, AX, BX, CX))
#define P6(t, R) PACKED(fmadd, t, R) PACKED(fmsub, t, R) PACKED(fnmadd, t, R) PACKED(fnmsub, t, R)  \
  PACKED(fmaddsub, t, R) PACKED(fmsubadd, t, R) SCALAR(fmadd, t, R) SCALAR(fmsub, t, R)          \
  SCALAR(fnmadd, t, R) SCALAR(fnmsub, t, R)
P6(cur, 4)
ROUNDS(P6)
SHORTER(fmadd) SHORTER(fmsub) SHORTER(fnmadd) SHORTER(fnmsub) SHORTER(fmaddsub) SHORTER(fmsubadd)

#define O(n) {#n, n, 0}
#define OP(op, t) O(op##512_##t), O(op##512m_##t), O(op##512m3_##t), O(op##512z_##t),
#define OS(op, t) O(op##sh_##t), O(op##shm_##t), O(op##shm3_##t), O(op##shz_##t),
#define OALL(t) OP(fmadd, t) OP(fmsub, t) OP(fnmadd, t) OP(fnmsub, t) OP(fmaddsub, t) OP(fmsubadd, t) \
  OS(fmadd, t) OS(fmsub, t) OS(fnmadd, t) OS(fnmsub, t)
#define OSH(op) O(op##256), O(op##256m), O(op##256m3), O(op##256z), O(op##128), O(op##128m),     \
  O(op##128m3), O(op##128z),
static const struct opent ops[] = {OALL(cur) OALL(rn) OALL(rd) OALL(ru) OALL(rz)
                                   OSH(fmadd) OSH(fmsub) OSH(fnmadd) OSH(fnmsub) OSH(fmaddsub) OSH(fmsubadd)};

int main(void) {
  run_ops(ops, COUNTOF(ops), 20, prep_fma);
  return 0;
}
