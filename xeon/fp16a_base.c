// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a, the base: half arithmetic that clang writes as generic IR (packed, scalar,
// masked, square root, reductions) and the moves, blends and sets of half vectors, which must
// keep every bit (a signalling NaN included).
#include "fp16a_common.h"

#define BIN(op)                                                                                  \
  VOP(op##512, __m512h, _mm512_##op##_ph(AH, BH))                                                \
  VOP(op##512m, __m512h, _mm512_mask_##op##_ph(CH, (__mmask32)m, AH, BH))                        \
  VOP(op##256z, __m256h, _mm256_maskz_##op##_ph((__mmask16)m, AY, BY))                           \
  VOP(op##128, __m128h, _mm_##op##_ph(AX, BX))                                                   \
  VOP(op##sh, __m128h, _mm_##op##_sh(AX, BX))                                                    \
  VOP(op##shm, __m128h, _mm_mask_##op##_sh(CX, (__mmask8)m, AX, BX))
BIN(add) BIN(sub) BIN(mul) BIN(div)
VOP(sqrt512, __m512h, _mm512_sqrt_ph(AH))
VOP(sqrt512m, __m512h, _mm512_mask_sqrt_ph(CH, (__mmask32)m, AH))
VOP(sqrt256z, __m256h, _mm256_maskz_sqrt_ph((__mmask16)m, AY))
VOP(sqrt128, __m128h, _mm_sqrt_ph(AX))
VOP(sqrtsh, __m128h, _mm_sqrt_sh(AX, BX))
#define RED(w, T, A)                                                                             \
  VOP(radd##w, T, _mm##w##_set1_ph(_mm##w##_reduce_add_ph(A)))                                   \
  VOP(rmul##w, T, _mm##w##_set1_ph(_mm##w##_reduce_mul_ph(A)))                                   \
  VOP(rmax##w, T, _mm##w##_set1_ph(_mm##w##_reduce_max_ph(A)))                                   \
  VOP(rmin##w, T, _mm##w##_set1_ph(_mm##w##_reduce_min_ph(A)))
RED(512, __m512h, AH)
RED(256, __m256h, AY)
RED(, __m128h, AX)
VOP(abs512, __m512h, _mm512_abs_ph(AH))
VOP(blend512, __m512h, _mm512_mask_blend_ph((__mmask32)m, AH, BH))
VOP(movesh, __m128h, _mm_move_sh(AX, BX))
VOP(movem, __m128h, _mm_mask_move_sh(CX, (__mmask8)m, AX, BX))
VOP(movez, __m128h, _mm_maskz_move_sh((__mmask8)m, AX, BX))
VOP(loadm, __m128h, _mm_mask_load_sh(CX, (__mmask8)m, (const void *)b))
VOP(loadz, __m128h, _mm_maskz_load_sh((__mmask8)m, (const void *)b))
VOP(set1, __m512h, _mm512_set1_ph(_mm_cvtsh_h(AX)))
VOP(setsh, __m128h, _mm_set_sh(_mm256_cvtsh_h(AY)))
VOP(perm, __m512h, _mm512_permutexvar_ph(IN(__m512i, b), AH))
VOP(perm2, __m256h, _mm256_permutex2var_ph(AY, IN(__m256i, c), BY))

#define O(n) {#n, n, 0}
#define OB(op) O(op##512), O(op##512m), O(op##256z), O(op##128), O(op##sh), O(op##shm)
static const struct opent arith[] = {OB(add), OB(sub), OB(mul), OB(div), O(sqrt512), O(sqrt512m), O(sqrt256z),
                                     O(sqrt128), O(sqrtsh)};
static const struct opent sums[] = {O(radd512), O(rmul512), O(radd256), O(rmul256), O(radd), O(rmul)};
static const struct opent minmax[] = {O(rmax512), O(rmin512), O(rmax256), O(rmin256), O(rmax), O(rmin)};
static const struct opent moves[] = {O(abs512), O(blend512), O(movesh), O(movem), O(movez), O(loadm), O(loadz),
                                     O(set1), O(setsh), O(perm), O(perm2)};

int main(void) {
  run_ops(arith, COUNTOF(arith), 250, prep16_1nan);
  run_ops(sums, COUNTOF(sums), 250, prep16_onenan);
  run_ops(minmax, COUNTOF(minmax), 250, prep16_nonan);
  run_ops(moves, COUNTOF(moves), 120, prep16);
  // every half value through the square root, every mode
  for (int m = 0; m < NCSR; m++) {
    uint64_t h = SEED;
    for (uint32_t x = 0; x < 0x10000; x += 32) {
      V a, o;
      for (int i = 0; i < 32; i++)
        put16(&a, i, (uint16_t)(x + i));
      _mm_setcsr(csr_of[m]);
      sqrt512(&a, &a, &a, 0, &o);
      _mm_setcsr(0x1F80);
      h = hbytes(h, &o, 64);
    }
    printf("allsqrt-%s %016llx\n", csr_name[m], (unsigned long long)h);
  }
  return 0;
}
