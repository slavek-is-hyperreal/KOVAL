// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: add, sub, mul, div, sqrt, min and max by name: every embedded rounding, the
// current direction, masked, zero-masked and scalar forms, every MXCSR mode.
#include "fp16a_common.h"

#define M32 (__mmask32)m
#define M8 (__mmask8)m
// embedded rounding: 4 is the current direction, 8 + mode the static ones
#define ROUNDS(F) F(cur, 4) F(rn, 8) F(rd, 9) F(ru, 10) F(rz, 11)
#define BIN(op, t, R)                                                                              \
  VOP(op##512_##t, __m512h, _mm512_##op##_round_ph(AH, BH, R))                                     \
  VOP(op##512m_##t, __m512h, _mm512_mask_##op##_round_ph(CH, M32, AH, BH, R))                      \
  VOP(op##512z_##t, __m512h, _mm512_maskz_##op##_round_ph(M32, AH, BH, R))                         \
  VOP(op##sh_##t, __m128h, _mm_##op##_round_sh(AX, BX, R))                                         \
  VOP(op##shm_##t, __m128h, _mm_mask_##op##_round_sh(CX, M8, AX, BX, R))                           \
  VOP(op##shz_##t, __m128h, _mm_maskz_##op##_round_sh(M8, AX, BX, R))
#define ADDS(t, R) BIN(add, t, R)
#define SUBS(t, R) BIN(sub, t, R)
#define MULS(t, R) BIN(mul, t, R)
#define DIVS(t, R) BIN(div, t, R)
ROUNDS(ADDS) ROUNDS(SUBS) ROUNDS(MULS) ROUNDS(DIVS)
#define SQ(t, R)                                                                                   \
  VOP(sqrt512_##t, __m512h, _mm512_sqrt_round_ph(AH, R))                                           \
  VOP(sqrt512m_##t, __m512h, _mm512_mask_sqrt_round_ph(CH, M32, AH, R))                            \
  VOP(sqrt512z_##t, __m512h, _mm512_maskz_sqrt_round_ph(M32, AH, R))                               \
  VOP(sqrtsh_##t, __m128h, _mm_sqrt_round_sh(AX, BX, R))                                           \
  VOP(sqrtshm_##t, __m128h, _mm_mask_sqrt_round_sh(CX, M8, AX, BX, R))                             \
  VOP(sqrtshz_##t, __m128h, _mm_maskz_sqrt_round_sh(M8, AX, BX, R))
ROUNDS(SQ)
// min and max have "suppress all exceptions" only (8), no rounding
#define MM(op)                                                                                     \
  VOP(op##512, __m512h, _mm512_##op##_ph(AH, BH))                                                  \
  VOP(op##512s, __m512h, _mm512_##op##_round_ph(AH, BH, 8))                                        \
  VOP(op##512m, __m512h, _mm512_mask_##op##_ph(CH, M32, AH, BH))                                   \
  VOP(op##512z, __m512h, _mm512_maskz_##op##_round_ph(M32, AH, BH, 8))                             \
  VOP(op##256, __m256h, _mm256_##op##_ph(AY, BY))                                                  \
  VOP(op##256m, __m256h, _mm256_mask_##op##_ph(CY, (__mmask16)m, AY, BY))                          \
  VOP(op##128, __m128h, _mm_##op##_ph(AX, BX))                                                     \
  VOP(op##128z, __m128h, _mm_maskz_##op##_ph(M8, AX, BX))                                          \
  VOP(op##sh, __m128h, _mm_##op##_sh(AX, BX))                                                      \
  VOP(op##shm, __m128h, _mm_mask_##op##_round_sh(CX, M8, AX, BX, 8))                               \
  VOP(op##shz, __m128h, _mm_maskz_##op##_sh(M8, AX, BX))
MM(min) MM(max)

#define O(n) {#n, n, 0}
#define OS(op, t) O(op##512_##t), O(op##512m_##t), O(op##512z_##t), O(op##sh_##t), O(op##shm_##t), O(op##shz_##t),
#define STATIC(op) OS(op, rn) OS(op, rd) OS(op, ru) OS(op, rz)
#define OM(op) O(op##512), O(op##512s), O(op##512m), O(op##512z), O(op##256), O(op##256m), O(op##128),  \
  O(op##128z), O(op##sh), O(op##shm), O(op##shz)
// the current direction is written as generic IR by clang (packed), so one NaN per lane
// Not the masked scalar sqrt: clang writes it as generic llvm.sqrt, and the native build (the oracle)
// then emits vsqrtsh with its two sources swapped; the same code is checked with a static rounding.
static const struct opent current[] = {OS(add, cur) OS(sub, cur) OS(mul, cur) OS(div, cur)
                                       O(sqrt512_cur), O(sqrt512m_cur), O(sqrt512z_cur), O(sqrtsh_cur)};
static const struct opent fixed[] = {STATIC(add) STATIC(sub) STATIC(mul) STATIC(div) STATIC(sqrt) OM(min), OM(max)};

int main(void) {
  run_ops(current, COUNTOF(current), 60, prep16_1nan);
  run_ops(fixed, COUNTOF(fixed), 60, prep16);
  // every half value through the square root: each static rounding, under each MXCSR mode
  static const struct opent roots[] = {O(sqrt512_rn), O(sqrt512_rd), O(sqrt512_ru), O(sqrt512_rz)};
  for (unsigned k = 0; k < COUNTOF(roots); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      for (uint32_t x = 0; x < 0x10000; x += 32) {
        V a, o;
        for (int i = 0; i < 32; i++)
          put16(&a, i, (uint16_t)(x + i));
        _mm_setcsr(csr_of[m]);
        roots[k].f(&a, &a, &a, 0, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, 64);
      }
      printf("all%s-%s %016llx\n", roots[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
