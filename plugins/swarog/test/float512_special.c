// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// rndscale, reduce, range, getexp, getmant, scalef, fixupimm, fpclass.
#include "float512_common.h"
// b: often a small number with a fraction (exponents for scalef); tables random or with one
// response in every nibble.
static void prep_special(V *a, V *b, V *c, int dbl, int it) {
  pair(a, b, dbl, it);
  fillv(c, dbl);
  if (it % 3 == 0)
    for (int i = 0; i < (dbl ? 8 : 16); i++) {
      int n = (int)(rnd() % 700) - 350;
      if (rnd() & 1) n *= 4;
      if (dbl) ((double *)b)[i] = n + (int)(rnd() % 4) * 0.25;
      else ((float *)b)[i] = (float)(n / 3) + (int)(rnd() % 4) * 0.25f;
    }
  if (it % 7 == 0)
    for (int i = 0; i < 16; i++) c->d[i] = 0x11111111u * (unsigned)((it / 7 + i) & 15);
  if (it % 11 == 0 && !dbl) for (int i = 0; i < 16; i += 3) a->d[i] = 0x3F800000u;
  if (it % 11 == 0 && dbl) for (int i = 0; i < 8; i += 3) a->q[i] = 0x3FF0000000000000ull;
}
VOP(rndscale_ps128_00, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 0))
VOP(reduce_ps128_00, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 0))
VOP(rndscale_ps128_01, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 1))
VOP(reduce_ps128_01, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 1))
VOP(rndscale_ps128_02, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 2))
VOP(reduce_ps128_02, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 2))
VOP(rndscale_ps128_03, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 3))
VOP(reduce_ps128_03, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 3))
VOP(rndscale_ps128_04, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 4))
VOP(reduce_ps128_04, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 4))
VOP(rndscale_ps128_10, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 16))
VOP(reduce_ps128_10, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 16))
VOP(rndscale_ps128_11, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 17))
VOP(reduce_ps128_11, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 17))
VOP(rndscale_ps128_12, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 18))
VOP(reduce_ps128_12, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 18))
VOP(rndscale_ps128_13, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 19))
VOP(reduce_ps128_13, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 19))
VOP(rndscale_ps128_14, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 20))
VOP(reduce_ps128_14, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 20))
VOP(rndscale_ps128_42, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 66))
VOP(reduce_ps128_42, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 66))
VOP(rndscale_ps128_74, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 116))
VOP(reduce_ps128_74, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 116))
VOP(rndscale_ps128_f1, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 241))
VOP(reduce_ps128_f1, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 241))
VOP(rndscale_ps128_f2, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 242))
VOP(reduce_ps128_f2, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 242))
VOP(rndscale_ps128_08, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 8))
VOP(reduce_ps128_08, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 8))
VOP(rndscale_ps128_fb, __m128, _mm_mask_roundscale_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 251))
VOP(reduce_ps128_fb, __m128, _mm_mask_reduce_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), 251))
VOP(range_ps128_0, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 0))
VOP(getmant_ps128_0, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps128_1, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 1))
VOP(getmant_ps128_1, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps128_2, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 2))
VOP(getmant_ps128_2, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps128_3, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 3))
VOP(getmant_ps128_3, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps128_4, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(getmant_ps128_4, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps128_5, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 5))
VOP(getmant_ps128_5, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps128_6, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 6))
VOP(getmant_ps128_6, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps128_7, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 7))
VOP(getmant_ps128_7, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps128_8, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(getmant_ps128_8, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps128_9, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(getmant_ps128_9, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps128_10, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(getmant_ps128_10, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps128_11, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(getmant_ps128_11, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps128_12, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 12))
VOP(getmant_ps128_12, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps128_13, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 13))
VOP(getmant_ps128_13, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps128_14, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 14))
VOP(getmant_ps128_14, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps128_15, __m128, _mm_mask_range_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 15))
VOP(getmant_ps128_15, __m128, _mm_mask_getmant_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_ps128, __m128, _mm_mask_getexp_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs)))
VOP(scalef_ps128, __m128, _mm_mask_scalef_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs)))
VOP(fixupimm_ps128, __m128, _mm_mask_fixupimm_ps(IN(__m128, &a->xs), m, IN(__m128, &b->xs), IN(__m128i, &c->xi), 0))
VOP(fixupimmz_ps128, __m128, _mm_maskz_fixupimm_ps(m, IN(__m128, &a->xs), IN(__m128, &b->xs), IN(__m128i, &c->xi), 0xFF))
VOP(fpclass_ps128_01, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 1))
VOP(fpclass_ps128_02, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 2))
VOP(fpclass_ps128_04, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 4))
VOP(fpclass_ps128_08, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 8))
VOP(fpclass_ps128_10, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 16))
VOP(fpclass_ps128_20, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 32))
VOP(fpclass_ps128_40, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 64))
VOP(fpclass_ps128_80, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 128))
VOP(fpclass_ps128_5a, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 90))
VOP(fpclass_ps128_a5, __mmask8, _mm_fpclass_ps_mask(IN(__m128, &a->xs), 165))
VOP(rndscale_ps256_00, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 0))
VOP(reduce_ps256_00, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 0))
VOP(rndscale_ps256_01, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 1))
VOP(reduce_ps256_01, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 1))
VOP(rndscale_ps256_02, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 2))
VOP(reduce_ps256_02, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 2))
VOP(rndscale_ps256_03, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 3))
VOP(reduce_ps256_03, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 3))
VOP(rndscale_ps256_04, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 4))
VOP(reduce_ps256_04, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 4))
VOP(rndscale_ps256_10, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 16))
VOP(reduce_ps256_10, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 16))
VOP(rndscale_ps256_11, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 17))
VOP(reduce_ps256_11, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 17))
VOP(rndscale_ps256_12, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 18))
VOP(reduce_ps256_12, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 18))
VOP(rndscale_ps256_13, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 19))
VOP(reduce_ps256_13, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 19))
VOP(rndscale_ps256_14, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 20))
VOP(reduce_ps256_14, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 20))
VOP(rndscale_ps256_42, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 66))
VOP(reduce_ps256_42, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 66))
VOP(rndscale_ps256_74, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 116))
VOP(reduce_ps256_74, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 116))
VOP(rndscale_ps256_f1, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 241))
VOP(reduce_ps256_f1, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 241))
VOP(rndscale_ps256_f2, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 242))
VOP(reduce_ps256_f2, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 242))
VOP(rndscale_ps256_08, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 8))
VOP(reduce_ps256_08, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 8))
VOP(rndscale_ps256_fb, __m256, _mm256_mask_roundscale_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 251))
VOP(reduce_ps256_fb, __m256, _mm256_mask_reduce_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), 251))
VOP(range_ps256_0, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 0))
VOP(getmant_ps256_0, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps256_1, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 1))
VOP(getmant_ps256_1, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps256_2, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 2))
VOP(getmant_ps256_2, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps256_3, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 3))
VOP(getmant_ps256_3, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps256_4, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 4))
VOP(getmant_ps256_4, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps256_5, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 5))
VOP(getmant_ps256_5, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps256_6, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 6))
VOP(getmant_ps256_6, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps256_7, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 7))
VOP(getmant_ps256_7, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps256_8, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 8))
VOP(getmant_ps256_8, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps256_9, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 9))
VOP(getmant_ps256_9, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps256_10, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 10))
VOP(getmant_ps256_10, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps256_11, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 11))
VOP(getmant_ps256_11, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps256_12, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 12))
VOP(getmant_ps256_12, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps256_13, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 13))
VOP(getmant_ps256_13, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps256_14, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 14))
VOP(getmant_ps256_14, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps256_15, __m256, _mm256_mask_range_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys), 15))
VOP(getmant_ps256_15, __m256, _mm256_mask_getmant_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_ps256, __m256, _mm256_mask_getexp_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys)))
VOP(scalef_ps256, __m256, _mm256_mask_scalef_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys), IN(__m256, &b->ys)))
VOP(fixupimm_ps256, __m256, _mm256_mask_fixupimm_ps(IN(__m256, &a->ys), m, IN(__m256, &b->ys), IN(__m256i, &c->yi), 0))
VOP(fixupimmz_ps256, __m256, _mm256_maskz_fixupimm_ps(m, IN(__m256, &a->ys), IN(__m256, &b->ys), IN(__m256i, &c->yi), 0xFF))
VOP(fpclass_ps256_01, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 1))
VOP(fpclass_ps256_02, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 2))
VOP(fpclass_ps256_04, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 4))
VOP(fpclass_ps256_08, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 8))
VOP(fpclass_ps256_10, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 16))
VOP(fpclass_ps256_20, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 32))
VOP(fpclass_ps256_40, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 64))
VOP(fpclass_ps256_80, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 128))
VOP(fpclass_ps256_5a, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 90))
VOP(fpclass_ps256_a5, __mmask8, _mm256_fpclass_ps_mask(IN(__m256, &a->ys), 165))
VOP(rndscale_ps512_00, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 0))
VOP(reduce_ps512_00, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 0))
VOP(rndscale_ps512_01, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 1))
VOP(reduce_ps512_01, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 1))
VOP(rndscale_ps512_02, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 2))
VOP(reduce_ps512_02, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 2))
VOP(rndscale_ps512_03, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 3))
VOP(reduce_ps512_03, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 3))
VOP(rndscale_ps512_04, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 4))
VOP(reduce_ps512_04, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 4))
VOP(rndscale_ps512_10, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 16))
VOP(reduce_ps512_10, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 16))
VOP(rndscale_ps512_11, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 17))
VOP(reduce_ps512_11, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 17))
VOP(rndscale_ps512_12, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 18))
VOP(reduce_ps512_12, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 18))
VOP(rndscale_ps512_13, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 19))
VOP(reduce_ps512_13, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 19))
VOP(rndscale_ps512_14, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 20))
VOP(reduce_ps512_14, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 20))
VOP(rndscale_ps512_42, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 66))
VOP(reduce_ps512_42, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 66))
VOP(rndscale_ps512_74, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 116))
VOP(reduce_ps512_74, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 116))
VOP(rndscale_ps512_f1, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 241))
VOP(reduce_ps512_f1, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 241))
VOP(rndscale_ps512_f2, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 242))
VOP(reduce_ps512_f2, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 242))
VOP(rndscale_ps512_08, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 8))
VOP(reduce_ps512_08, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 8))
VOP(rndscale_ps512_fb, __m512, _mm512_mask_roundscale_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 251))
VOP(reduce_ps512_fb, __m512, _mm512_mask_reduce_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 251))
VOP(range_ps512_0, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 0))
VOP(getmant_ps512_0, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps512_1, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 1))
VOP(getmant_ps512_1, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps512_2, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 2))
VOP(getmant_ps512_2, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps512_3, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 3))
VOP(getmant_ps512_3, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ps512_4, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(getmant_ps512_4, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps512_5, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 5))
VOP(getmant_ps512_5, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps512_6, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 6))
VOP(getmant_ps512_6, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps512_7, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 7))
VOP(getmant_ps512_7, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ps512_8, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(getmant_ps512_8, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps512_9, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(getmant_ps512_9, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps512_10, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(getmant_ps512_10, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps512_11, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(getmant_ps512_11, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ps512_12, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 12))
VOP(getmant_ps512_12, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps512_13, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 13))
VOP(getmant_ps512_13, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps512_14, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 14))
VOP(getmant_ps512_14, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_ps512_15, __m512, _mm512_mask_range_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 15))
VOP(getmant_ps512_15, __m512, _mm512_mask_getmant_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_ps512, __m512, _mm512_mask_getexp_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs)))
VOP(scalef_ps512, __m512, _mm512_mask_scalef_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs)))
VOP(fixupimm_ps512, __m512, _mm512_mask_fixupimm_ps(IN(__m512, &a->zs), m, IN(__m512, &b->zs), IN(__m512i, &c->zi), 0))
VOP(fixupimmz_ps512, __m512, _mm512_maskz_fixupimm_ps(m, IN(__m512, &a->zs), IN(__m512, &b->zs), IN(__m512i, &c->zi), 0xFF))
VOP(fpclass_ps512_01, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 1))
VOP(fpclass_ps512_02, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 2))
VOP(fpclass_ps512_04, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 4))
VOP(fpclass_ps512_08, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 8))
VOP(fpclass_ps512_10, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 16))
VOP(fpclass_ps512_20, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 32))
VOP(fpclass_ps512_40, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 64))
VOP(fpclass_ps512_80, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 128))
VOP(fpclass_ps512_5a, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 90))
VOP(fpclass_ps512_a5, __mmask16, _mm512_fpclass_ps_mask(IN(__m512, &a->zs), 165))
VOP(scalef_ps512_cur, __m512, _mm512_mask_scalef_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(scalef_ps512_rn, __m512, _mm512_mask_scalef_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(scalef_ps512_rd, __m512, _mm512_mask_scalef_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(scalef_ps512_ru, __m512, _mm512_mask_scalef_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(scalef_ps512_rz, __m512, _mm512_mask_scalef_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(rndscale_ps512_sae, __m512, _mm512_mask_roundscale_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 0x24, 8))
VOP(reduce_ps512_sae, __m512, _mm512_mask_reduce_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 0x21, 8))
VOP(range_ps512_sae, __m512, _mm512_mask_range_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), IN(__m512, &b->zs), 5, 8))
VOP(getexp_ps512_sae, __m512, _mm512_mask_getexp_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), 8))
VOP(getmant_ps512_sae, __m512, _mm512_mask_getmant_round_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs), _MM_MANT_NORM_p75_1p5, _MM_MANT_SIGN_zero, 8))
VOP(fixupimm_ps512_sae, __m512, _mm512_mask_fixupimm_round_ps(IN(__m512, &a->zs), m, IN(__m512, &b->zs), IN(__m512i, &c->zi), 0, 8))
VOP(rndscale_ss_00, __m128, _mm_mask_roundscale_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 0))
VOP(reduce_ss_00, __m128, _mm_mask_reduce_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 0))
VOP(rndscale_ss_01, __m128, _mm_mask_roundscale_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 1))
VOP(reduce_ss_01, __m128, _mm_mask_reduce_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 1))
VOP(rndscale_ss_12, __m128, _mm_mask_roundscale_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 18))
VOP(reduce_ss_12, __m128, _mm_mask_reduce_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 18))
VOP(rndscale_ss_14, __m128, _mm_mask_roundscale_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 20))
VOP(reduce_ss_14, __m128, _mm_mask_reduce_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 20))
VOP(rndscale_ss_f3, __m128, _mm_mask_roundscale_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 243))
VOP(reduce_ss_f3, __m128, _mm_mask_reduce_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 243))
VOP(range_ss_0, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 0))
VOP(getmant_ss_0, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ss_1, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 1))
VOP(getmant_ss_1, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ss_2, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 2))
VOP(getmant_ss_2, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ss_3, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 3))
VOP(getmant_ss_3, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_ss_5, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 5))
VOP(getmant_ss_5, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_ss_10, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(getmant_ss_10, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_ss_15, __m128, _mm_mask_range_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 15))
VOP(getmant_ss_15, __m128, _mm_mask_getmant_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_ss, __m128, _mm_mask_getexp_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs)))
VOP(scalef_ss_cur, __m128, _mm_mask_scalef_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(scalef_ss_rn, __m128, _mm_mask_scalef_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(scalef_ss_rd, __m128, _mm_mask_scalef_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(scalef_ss_ru, __m128, _mm_mask_scalef_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(scalef_ss_rz, __m128, _mm_mask_scalef_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(fixupimm_ss, __m128, _mm_mask_fixupimm_ss(IN(__m128, &a->xs), m, IN(__m128, &b->xs), IN(__m128i, &c->xi), 0))
VOP(fixupimmz_ss, __m128, _mm_maskz_fixupimm_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), IN(__m128i, &c->xi), 0))
VOP(fpclass_ss_01, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 1))
VOP(fpclass_ss_02, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 2))
VOP(fpclass_ss_04, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 4))
VOP(fpclass_ss_08, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 8))
VOP(fpclass_ss_10, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 16))
VOP(fpclass_ss_20, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 32))
VOP(fpclass_ss_40, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 64))
VOP(fpclass_ss_80, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 128))
VOP(fpclass_ss_5a, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 90))
VOP(fpclass_ss_a5, __mmask8, _mm_mask_fpclass_ss_mask(m, IN(__m128, &a->xs), 165))
VOP(rndscale_pd128_00, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 0))
VOP(reduce_pd128_00, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 0))
VOP(rndscale_pd128_01, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 1))
VOP(reduce_pd128_01, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 1))
VOP(rndscale_pd128_02, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 2))
VOP(reduce_pd128_02, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 2))
VOP(rndscale_pd128_03, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 3))
VOP(reduce_pd128_03, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 3))
VOP(rndscale_pd128_04, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 4))
VOP(reduce_pd128_04, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 4))
VOP(rndscale_pd128_10, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 16))
VOP(reduce_pd128_10, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 16))
VOP(rndscale_pd128_11, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 17))
VOP(reduce_pd128_11, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 17))
VOP(rndscale_pd128_12, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 18))
VOP(reduce_pd128_12, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 18))
VOP(rndscale_pd128_13, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 19))
VOP(reduce_pd128_13, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 19))
VOP(rndscale_pd128_14, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 20))
VOP(reduce_pd128_14, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 20))
VOP(rndscale_pd128_42, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 66))
VOP(reduce_pd128_42, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 66))
VOP(rndscale_pd128_74, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 116))
VOP(reduce_pd128_74, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 116))
VOP(rndscale_pd128_f1, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 241))
VOP(reduce_pd128_f1, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 241))
VOP(rndscale_pd128_f2, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 242))
VOP(reduce_pd128_f2, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 242))
VOP(rndscale_pd128_08, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 8))
VOP(reduce_pd128_08, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 8))
VOP(rndscale_pd128_fb, __m128d, _mm_mask_roundscale_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 251))
VOP(reduce_pd128_fb, __m128d, _mm_mask_reduce_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), 251))
VOP(range_pd128_0, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0))
VOP(getmant_pd128_0, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd128_1, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1))
VOP(getmant_pd128_1, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd128_2, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 2))
VOP(getmant_pd128_2, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd128_3, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 3))
VOP(getmant_pd128_3, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd128_4, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(getmant_pd128_4, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd128_5, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 5))
VOP(getmant_pd128_5, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd128_6, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 6))
VOP(getmant_pd128_6, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd128_7, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 7))
VOP(getmant_pd128_7, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd128_8, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(getmant_pd128_8, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd128_9, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(getmant_pd128_9, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd128_10, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(getmant_pd128_10, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd128_11, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(getmant_pd128_11, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd128_12, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 12))
VOP(getmant_pd128_12, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd128_13, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 13))
VOP(getmant_pd128_13, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd128_14, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 14))
VOP(getmant_pd128_14, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd128_15, __m128d, _mm_mask_range_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 15))
VOP(getmant_pd128_15, __m128d, _mm_mask_getmant_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_pd128, __m128d, _mm_mask_getexp_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd)))
VOP(scalef_pd128, __m128d, _mm_mask_scalef_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd)))
VOP(fixupimm_pd128, __m128d, _mm_mask_fixupimm_pd(IN(__m128d, &a->xd), m, IN(__m128d, &b->xd), IN(__m128i, &c->xi), 0))
VOP(fixupimmz_pd128, __m128d, _mm_maskz_fixupimm_pd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), IN(__m128i, &c->xi), 0xFF))
VOP(fpclass_pd128_01, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 1))
VOP(fpclass_pd128_02, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 2))
VOP(fpclass_pd128_04, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 4))
VOP(fpclass_pd128_08, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 8))
VOP(fpclass_pd128_10, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 16))
VOP(fpclass_pd128_20, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 32))
VOP(fpclass_pd128_40, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 64))
VOP(fpclass_pd128_80, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 128))
VOP(fpclass_pd128_5a, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 90))
VOP(fpclass_pd128_a5, __mmask8, _mm_fpclass_pd_mask(IN(__m128d, &a->xd), 165))
VOP(rndscale_pd256_00, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 0))
VOP(reduce_pd256_00, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 0))
VOP(rndscale_pd256_01, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 1))
VOP(reduce_pd256_01, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 1))
VOP(rndscale_pd256_02, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 2))
VOP(reduce_pd256_02, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 2))
VOP(rndscale_pd256_03, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 3))
VOP(reduce_pd256_03, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 3))
VOP(rndscale_pd256_04, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 4))
VOP(reduce_pd256_04, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 4))
VOP(rndscale_pd256_10, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 16))
VOP(reduce_pd256_10, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 16))
VOP(rndscale_pd256_11, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 17))
VOP(reduce_pd256_11, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 17))
VOP(rndscale_pd256_12, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 18))
VOP(reduce_pd256_12, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 18))
VOP(rndscale_pd256_13, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 19))
VOP(reduce_pd256_13, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 19))
VOP(rndscale_pd256_14, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 20))
VOP(reduce_pd256_14, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 20))
VOP(rndscale_pd256_42, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 66))
VOP(reduce_pd256_42, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 66))
VOP(rndscale_pd256_74, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 116))
VOP(reduce_pd256_74, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 116))
VOP(rndscale_pd256_f1, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 241))
VOP(reduce_pd256_f1, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 241))
VOP(rndscale_pd256_f2, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 242))
VOP(reduce_pd256_f2, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 242))
VOP(rndscale_pd256_08, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 8))
VOP(reduce_pd256_08, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 8))
VOP(rndscale_pd256_fb, __m256d, _mm256_mask_roundscale_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 251))
VOP(reduce_pd256_fb, __m256d, _mm256_mask_reduce_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), 251))
VOP(range_pd256_0, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 0))
VOP(getmant_pd256_0, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd256_1, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 1))
VOP(getmant_pd256_1, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd256_2, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 2))
VOP(getmant_pd256_2, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd256_3, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 3))
VOP(getmant_pd256_3, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd256_4, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 4))
VOP(getmant_pd256_4, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd256_5, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 5))
VOP(getmant_pd256_5, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd256_6, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 6))
VOP(getmant_pd256_6, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd256_7, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 7))
VOP(getmant_pd256_7, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd256_8, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 8))
VOP(getmant_pd256_8, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd256_9, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 9))
VOP(getmant_pd256_9, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd256_10, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 10))
VOP(getmant_pd256_10, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd256_11, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 11))
VOP(getmant_pd256_11, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd256_12, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 12))
VOP(getmant_pd256_12, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd256_13, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 13))
VOP(getmant_pd256_13, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd256_14, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 14))
VOP(getmant_pd256_14, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd256_15, __m256d, _mm256_mask_range_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), 15))
VOP(getmant_pd256_15, __m256d, _mm256_mask_getmant_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_pd256, __m256d, _mm256_mask_getexp_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd)))
VOP(scalef_pd256, __m256d, _mm256_mask_scalef_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd), IN(__m256d, &b->yd)))
VOP(fixupimm_pd256, __m256d, _mm256_mask_fixupimm_pd(IN(__m256d, &a->yd), m, IN(__m256d, &b->yd), IN(__m256i, &c->yi), 0))
VOP(fixupimmz_pd256, __m256d, _mm256_maskz_fixupimm_pd(m, IN(__m256d, &a->yd), IN(__m256d, &b->yd), IN(__m256i, &c->yi), 0xFF))
VOP(fpclass_pd256_01, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 1))
VOP(fpclass_pd256_02, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 2))
VOP(fpclass_pd256_04, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 4))
VOP(fpclass_pd256_08, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 8))
VOP(fpclass_pd256_10, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 16))
VOP(fpclass_pd256_20, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 32))
VOP(fpclass_pd256_40, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 64))
VOP(fpclass_pd256_80, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 128))
VOP(fpclass_pd256_5a, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 90))
VOP(fpclass_pd256_a5, __mmask8, _mm256_fpclass_pd_mask(IN(__m256d, &a->yd), 165))
VOP(rndscale_pd512_00, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 0))
VOP(reduce_pd512_00, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 0))
VOP(rndscale_pd512_01, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 1))
VOP(reduce_pd512_01, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 1))
VOP(rndscale_pd512_02, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 2))
VOP(reduce_pd512_02, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 2))
VOP(rndscale_pd512_03, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 3))
VOP(reduce_pd512_03, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 3))
VOP(rndscale_pd512_04, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 4))
VOP(reduce_pd512_04, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 4))
VOP(rndscale_pd512_10, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 16))
VOP(reduce_pd512_10, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 16))
VOP(rndscale_pd512_11, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 17))
VOP(reduce_pd512_11, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 17))
VOP(rndscale_pd512_12, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 18))
VOP(reduce_pd512_12, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 18))
VOP(rndscale_pd512_13, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 19))
VOP(reduce_pd512_13, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 19))
VOP(rndscale_pd512_14, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 20))
VOP(reduce_pd512_14, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 20))
VOP(rndscale_pd512_42, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 66))
VOP(reduce_pd512_42, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 66))
VOP(rndscale_pd512_74, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 116))
VOP(reduce_pd512_74, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 116))
VOP(rndscale_pd512_f1, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 241))
VOP(reduce_pd512_f1, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 241))
VOP(rndscale_pd512_f2, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 242))
VOP(reduce_pd512_f2, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 242))
VOP(rndscale_pd512_08, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 8))
VOP(reduce_pd512_08, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 8))
VOP(rndscale_pd512_fb, __m512d, _mm512_mask_roundscale_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 251))
VOP(reduce_pd512_fb, __m512d, _mm512_mask_reduce_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 251))
VOP(range_pd512_0, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 0))
VOP(getmant_pd512_0, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd512_1, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 1))
VOP(getmant_pd512_1, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd512_2, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 2))
VOP(getmant_pd512_2, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd512_3, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 3))
VOP(getmant_pd512_3, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_pd512_4, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(getmant_pd512_4, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd512_5, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 5))
VOP(getmant_pd512_5, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd512_6, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 6))
VOP(getmant_pd512_6, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd512_7, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 7))
VOP(getmant_pd512_7, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_pd512_8, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(getmant_pd512_8, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd512_9, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(getmant_pd512_9, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd512_10, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(getmant_pd512_10, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd512_11, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(getmant_pd512_11, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_pd512_12, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 12))
VOP(getmant_pd512_12, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd512_13, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 13))
VOP(getmant_pd512_13, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd512_14, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 14))
VOP(getmant_pd512_14, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(range_pd512_15, __m512d, _mm512_mask_range_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 15))
VOP(getmant_pd512_15, __m512d, _mm512_mask_getmant_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_pd512, __m512d, _mm512_mask_getexp_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd)))
VOP(scalef_pd512, __m512d, _mm512_mask_scalef_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd)))
VOP(fixupimm_pd512, __m512d, _mm512_mask_fixupimm_pd(IN(__m512d, &a->zd), m, IN(__m512d, &b->zd), IN(__m512i, &c->zi), 0))
VOP(fixupimmz_pd512, __m512d, _mm512_maskz_fixupimm_pd(m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), IN(__m512i, &c->zi), 0xFF))
VOP(fpclass_pd512_01, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 1))
VOP(fpclass_pd512_02, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 2))
VOP(fpclass_pd512_04, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 4))
VOP(fpclass_pd512_08, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 8))
VOP(fpclass_pd512_10, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 16))
VOP(fpclass_pd512_20, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 32))
VOP(fpclass_pd512_40, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 64))
VOP(fpclass_pd512_80, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 128))
VOP(fpclass_pd512_5a, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 90))
VOP(fpclass_pd512_a5, __mmask8, _mm512_fpclass_pd_mask(IN(__m512d, &a->zd), 165))
VOP(scalef_pd512_cur, __m512d, _mm512_mask_scalef_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(scalef_pd512_rn, __m512d, _mm512_mask_scalef_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(scalef_pd512_rd, __m512d, _mm512_mask_scalef_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(scalef_pd512_ru, __m512d, _mm512_mask_scalef_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(scalef_pd512_rz, __m512d, _mm512_mask_scalef_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(rndscale_pd512_sae, __m512d, _mm512_mask_roundscale_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 0x24, 8))
VOP(reduce_pd512_sae, __m512d, _mm512_mask_reduce_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 0x21, 8))
VOP(range_pd512_sae, __m512d, _mm512_mask_range_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), IN(__m512d, &b->zd), 5, 8))
VOP(getexp_pd512_sae, __m512d, _mm512_mask_getexp_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), 8))
VOP(getmant_pd512_sae, __m512d, _mm512_mask_getmant_round_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd), _MM_MANT_NORM_p75_1p5, _MM_MANT_SIGN_zero, 8))
VOP(fixupimm_pd512_sae, __m512d, _mm512_mask_fixupimm_round_pd(IN(__m512d, &a->zd), m, IN(__m512d, &b->zd), IN(__m512i, &c->zi), 0, 8))
VOP(rndscale_sd_00, __m128d, _mm_mask_roundscale_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0))
VOP(reduce_sd_00, __m128d, _mm_mask_reduce_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0))
VOP(rndscale_sd_01, __m128d, _mm_mask_roundscale_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1))
VOP(reduce_sd_01, __m128d, _mm_mask_reduce_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1))
VOP(rndscale_sd_12, __m128d, _mm_mask_roundscale_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 18))
VOP(reduce_sd_12, __m128d, _mm_mask_reduce_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 18))
VOP(rndscale_sd_14, __m128d, _mm_mask_roundscale_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 20))
VOP(reduce_sd_14, __m128d, _mm_mask_reduce_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 20))
VOP(rndscale_sd_f3, __m128d, _mm_mask_roundscale_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 243))
VOP(reduce_sd_f3, __m128d, _mm_mask_reduce_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 243))
VOP(range_sd_0, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0))
VOP(getmant_sd_0, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)0, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_sd_1, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1))
VOP(getmant_sd_1, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_sd_2, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 2))
VOP(getmant_sd_2, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_sd_3, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 3))
VOP(getmant_sd_3, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)0))
VOP(range_sd_5, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 5))
VOP(getmant_sd_5, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)1, (_MM_MANTISSA_SIGN_ENUM)1))
VOP(range_sd_10, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(getmant_sd_10, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)2, (_MM_MANTISSA_SIGN_ENUM)2))
VOP(range_sd_15, __m128d, _mm_mask_range_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 15))
VOP(getmant_sd_15, __m128d, _mm_mask_getmant_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), (_MM_MANTISSA_NORM_ENUM)3, (_MM_MANTISSA_SIGN_ENUM)3))
VOP(getexp_sd, __m128d, _mm_mask_getexp_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd)))
VOP(scalef_sd_cur, __m128d, _mm_mask_scalef_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(scalef_sd_rn, __m128d, _mm_mask_scalef_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(scalef_sd_rd, __m128d, _mm_mask_scalef_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(scalef_sd_ru, __m128d, _mm_mask_scalef_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(scalef_sd_rz, __m128d, _mm_mask_scalef_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(fixupimm_sd, __m128d, _mm_mask_fixupimm_sd(IN(__m128d, &a->xd), m, IN(__m128d, &b->xd), IN(__m128i, &c->xi), 0))
VOP(fixupimmz_sd, __m128d, _mm_maskz_fixupimm_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), IN(__m128i, &c->xi), 0))
VOP(fpclass_sd_01, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 1))
VOP(fpclass_sd_02, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 2))
VOP(fpclass_sd_04, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 4))
VOP(fpclass_sd_08, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 8))
VOP(fpclass_sd_10, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 16))
VOP(fpclass_sd_20, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 32))
VOP(fpclass_sd_40, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 64))
VOP(fpclass_sd_80, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 128))
VOP(fpclass_sd_5a, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 90))
VOP(fpclass_sd_a5, __mmask8, _mm_mask_fpclass_sd_mask(m, IN(__m128d, &a->xd), 165))
static const struct opent ops[] = {
    {"rndscale_ps128_00", rndscale_ps128_00, 0},
    {"reduce_ps128_00", reduce_ps128_00, 0},
    {"rndscale_ps128_01", rndscale_ps128_01, 0},
    {"reduce_ps128_01", reduce_ps128_01, 0},
    {"rndscale_ps128_02", rndscale_ps128_02, 0},
    {"reduce_ps128_02", reduce_ps128_02, 0},
    {"rndscale_ps128_03", rndscale_ps128_03, 0},
    {"reduce_ps128_03", reduce_ps128_03, 0},
    {"rndscale_ps128_04", rndscale_ps128_04, 0},
    {"reduce_ps128_04", reduce_ps128_04, 0},
    {"rndscale_ps128_10", rndscale_ps128_10, 0},
    {"reduce_ps128_10", reduce_ps128_10, 0},
    {"rndscale_ps128_11", rndscale_ps128_11, 0},
    {"reduce_ps128_11", reduce_ps128_11, 0},
    {"rndscale_ps128_12", rndscale_ps128_12, 0},
    {"reduce_ps128_12", reduce_ps128_12, 0},
    {"rndscale_ps128_13", rndscale_ps128_13, 0},
    {"reduce_ps128_13", reduce_ps128_13, 0},
    {"rndscale_ps128_14", rndscale_ps128_14, 0},
    {"reduce_ps128_14", reduce_ps128_14, 0},
    {"rndscale_ps128_42", rndscale_ps128_42, 0},
    {"reduce_ps128_42", reduce_ps128_42, 0},
    {"rndscale_ps128_74", rndscale_ps128_74, 0},
    {"reduce_ps128_74", reduce_ps128_74, 0},
    {"rndscale_ps128_f1", rndscale_ps128_f1, 0},
    {"reduce_ps128_f1", reduce_ps128_f1, 0},
    {"rndscale_ps128_f2", rndscale_ps128_f2, 0},
    {"reduce_ps128_f2", reduce_ps128_f2, 0},
    {"rndscale_ps128_08", rndscale_ps128_08, 0},
    {"reduce_ps128_08", reduce_ps128_08, 0},
    {"rndscale_ps128_fb", rndscale_ps128_fb, 0},
    {"reduce_ps128_fb", reduce_ps128_fb, 0},
    {"range_ps128_0", range_ps128_0, 0},
    {"getmant_ps128_0", getmant_ps128_0, 0},
    {"range_ps128_1", range_ps128_1, 0},
    {"getmant_ps128_1", getmant_ps128_1, 0},
    {"range_ps128_2", range_ps128_2, 0},
    {"getmant_ps128_2", getmant_ps128_2, 0},
    {"range_ps128_3", range_ps128_3, 0},
    {"getmant_ps128_3", getmant_ps128_3, 0},
    {"range_ps128_4", range_ps128_4, 0},
    {"getmant_ps128_4", getmant_ps128_4, 0},
    {"range_ps128_5", range_ps128_5, 0},
    {"getmant_ps128_5", getmant_ps128_5, 0},
    {"range_ps128_6", range_ps128_6, 0},
    {"getmant_ps128_6", getmant_ps128_6, 0},
    {"range_ps128_7", range_ps128_7, 0},
    {"getmant_ps128_7", getmant_ps128_7, 0},
    {"range_ps128_8", range_ps128_8, 0},
    {"getmant_ps128_8", getmant_ps128_8, 0},
    {"range_ps128_9", range_ps128_9, 0},
    {"getmant_ps128_9", getmant_ps128_9, 0},
    {"range_ps128_10", range_ps128_10, 0},
    {"getmant_ps128_10", getmant_ps128_10, 0},
    {"range_ps128_11", range_ps128_11, 0},
    {"getmant_ps128_11", getmant_ps128_11, 0},
    {"range_ps128_12", range_ps128_12, 0},
    {"getmant_ps128_12", getmant_ps128_12, 0},
    {"range_ps128_13", range_ps128_13, 0},
    {"getmant_ps128_13", getmant_ps128_13, 0},
    {"range_ps128_14", range_ps128_14, 0},
    {"getmant_ps128_14", getmant_ps128_14, 0},
    {"range_ps128_15", range_ps128_15, 0},
    {"getmant_ps128_15", getmant_ps128_15, 0},
    {"getexp_ps128", getexp_ps128, 0},
    {"scalef_ps128", scalef_ps128, 0},
    {"fixupimm_ps128", fixupimm_ps128, 0},
    {"fixupimmz_ps128", fixupimmz_ps128, 0},
    {"fpclass_ps128_01", fpclass_ps128_01, 0},
    {"fpclass_ps128_02", fpclass_ps128_02, 0},
    {"fpclass_ps128_04", fpclass_ps128_04, 0},
    {"fpclass_ps128_08", fpclass_ps128_08, 0},
    {"fpclass_ps128_10", fpclass_ps128_10, 0},
    {"fpclass_ps128_20", fpclass_ps128_20, 0},
    {"fpclass_ps128_40", fpclass_ps128_40, 0},
    {"fpclass_ps128_80", fpclass_ps128_80, 0},
    {"fpclass_ps128_5a", fpclass_ps128_5a, 0},
    {"fpclass_ps128_a5", fpclass_ps128_a5, 0},
    {"rndscale_ps256_00", rndscale_ps256_00, 0},
    {"reduce_ps256_00", reduce_ps256_00, 0},
    {"rndscale_ps256_01", rndscale_ps256_01, 0},
    {"reduce_ps256_01", reduce_ps256_01, 0},
    {"rndscale_ps256_02", rndscale_ps256_02, 0},
    {"reduce_ps256_02", reduce_ps256_02, 0},
    {"rndscale_ps256_03", rndscale_ps256_03, 0},
    {"reduce_ps256_03", reduce_ps256_03, 0},
    {"rndscale_ps256_04", rndscale_ps256_04, 0},
    {"reduce_ps256_04", reduce_ps256_04, 0},
    {"rndscale_ps256_10", rndscale_ps256_10, 0},
    {"reduce_ps256_10", reduce_ps256_10, 0},
    {"rndscale_ps256_11", rndscale_ps256_11, 0},
    {"reduce_ps256_11", reduce_ps256_11, 0},
    {"rndscale_ps256_12", rndscale_ps256_12, 0},
    {"reduce_ps256_12", reduce_ps256_12, 0},
    {"rndscale_ps256_13", rndscale_ps256_13, 0},
    {"reduce_ps256_13", reduce_ps256_13, 0},
    {"rndscale_ps256_14", rndscale_ps256_14, 0},
    {"reduce_ps256_14", reduce_ps256_14, 0},
    {"rndscale_ps256_42", rndscale_ps256_42, 0},
    {"reduce_ps256_42", reduce_ps256_42, 0},
    {"rndscale_ps256_74", rndscale_ps256_74, 0},
    {"reduce_ps256_74", reduce_ps256_74, 0},
    {"rndscale_ps256_f1", rndscale_ps256_f1, 0},
    {"reduce_ps256_f1", reduce_ps256_f1, 0},
    {"rndscale_ps256_f2", rndscale_ps256_f2, 0},
    {"reduce_ps256_f2", reduce_ps256_f2, 0},
    {"rndscale_ps256_08", rndscale_ps256_08, 0},
    {"reduce_ps256_08", reduce_ps256_08, 0},
    {"rndscale_ps256_fb", rndscale_ps256_fb, 0},
    {"reduce_ps256_fb", reduce_ps256_fb, 0},
    {"range_ps256_0", range_ps256_0, 0},
    {"getmant_ps256_0", getmant_ps256_0, 0},
    {"range_ps256_1", range_ps256_1, 0},
    {"getmant_ps256_1", getmant_ps256_1, 0},
    {"range_ps256_2", range_ps256_2, 0},
    {"getmant_ps256_2", getmant_ps256_2, 0},
    {"range_ps256_3", range_ps256_3, 0},
    {"getmant_ps256_3", getmant_ps256_3, 0},
    {"range_ps256_4", range_ps256_4, 0},
    {"getmant_ps256_4", getmant_ps256_4, 0},
    {"range_ps256_5", range_ps256_5, 0},
    {"getmant_ps256_5", getmant_ps256_5, 0},
    {"range_ps256_6", range_ps256_6, 0},
    {"getmant_ps256_6", getmant_ps256_6, 0},
    {"range_ps256_7", range_ps256_7, 0},
    {"getmant_ps256_7", getmant_ps256_7, 0},
    {"range_ps256_8", range_ps256_8, 0},
    {"getmant_ps256_8", getmant_ps256_8, 0},
    {"range_ps256_9", range_ps256_9, 0},
    {"getmant_ps256_9", getmant_ps256_9, 0},
    {"range_ps256_10", range_ps256_10, 0},
    {"getmant_ps256_10", getmant_ps256_10, 0},
    {"range_ps256_11", range_ps256_11, 0},
    {"getmant_ps256_11", getmant_ps256_11, 0},
    {"range_ps256_12", range_ps256_12, 0},
    {"getmant_ps256_12", getmant_ps256_12, 0},
    {"range_ps256_13", range_ps256_13, 0},
    {"getmant_ps256_13", getmant_ps256_13, 0},
    {"range_ps256_14", range_ps256_14, 0},
    {"getmant_ps256_14", getmant_ps256_14, 0},
    {"range_ps256_15", range_ps256_15, 0},
    {"getmant_ps256_15", getmant_ps256_15, 0},
    {"getexp_ps256", getexp_ps256, 0},
    {"scalef_ps256", scalef_ps256, 0},
    {"fixupimm_ps256", fixupimm_ps256, 0},
    {"fixupimmz_ps256", fixupimmz_ps256, 0},
    {"fpclass_ps256_01", fpclass_ps256_01, 0},
    {"fpclass_ps256_02", fpclass_ps256_02, 0},
    {"fpclass_ps256_04", fpclass_ps256_04, 0},
    {"fpclass_ps256_08", fpclass_ps256_08, 0},
    {"fpclass_ps256_10", fpclass_ps256_10, 0},
    {"fpclass_ps256_20", fpclass_ps256_20, 0},
    {"fpclass_ps256_40", fpclass_ps256_40, 0},
    {"fpclass_ps256_80", fpclass_ps256_80, 0},
    {"fpclass_ps256_5a", fpclass_ps256_5a, 0},
    {"fpclass_ps256_a5", fpclass_ps256_a5, 0},
    {"rndscale_ps512_00", rndscale_ps512_00, 0},
    {"reduce_ps512_00", reduce_ps512_00, 0},
    {"rndscale_ps512_01", rndscale_ps512_01, 0},
    {"reduce_ps512_01", reduce_ps512_01, 0},
    {"rndscale_ps512_02", rndscale_ps512_02, 0},
    {"reduce_ps512_02", reduce_ps512_02, 0},
    {"rndscale_ps512_03", rndscale_ps512_03, 0},
    {"reduce_ps512_03", reduce_ps512_03, 0},
    {"rndscale_ps512_04", rndscale_ps512_04, 0},
    {"reduce_ps512_04", reduce_ps512_04, 0},
    {"rndscale_ps512_10", rndscale_ps512_10, 0},
    {"reduce_ps512_10", reduce_ps512_10, 0},
    {"rndscale_ps512_11", rndscale_ps512_11, 0},
    {"reduce_ps512_11", reduce_ps512_11, 0},
    {"rndscale_ps512_12", rndscale_ps512_12, 0},
    {"reduce_ps512_12", reduce_ps512_12, 0},
    {"rndscale_ps512_13", rndscale_ps512_13, 0},
    {"reduce_ps512_13", reduce_ps512_13, 0},
    {"rndscale_ps512_14", rndscale_ps512_14, 0},
    {"reduce_ps512_14", reduce_ps512_14, 0},
    {"rndscale_ps512_42", rndscale_ps512_42, 0},
    {"reduce_ps512_42", reduce_ps512_42, 0},
    {"rndscale_ps512_74", rndscale_ps512_74, 0},
    {"reduce_ps512_74", reduce_ps512_74, 0},
    {"rndscale_ps512_f1", rndscale_ps512_f1, 0},
    {"reduce_ps512_f1", reduce_ps512_f1, 0},
    {"rndscale_ps512_f2", rndscale_ps512_f2, 0},
    {"reduce_ps512_f2", reduce_ps512_f2, 0},
    {"rndscale_ps512_08", rndscale_ps512_08, 0},
    {"reduce_ps512_08", reduce_ps512_08, 0},
    {"rndscale_ps512_fb", rndscale_ps512_fb, 0},
    {"reduce_ps512_fb", reduce_ps512_fb, 0},
    {"range_ps512_0", range_ps512_0, 0},
    {"getmant_ps512_0", getmant_ps512_0, 0},
    {"range_ps512_1", range_ps512_1, 0},
    {"getmant_ps512_1", getmant_ps512_1, 0},
    {"range_ps512_2", range_ps512_2, 0},
    {"getmant_ps512_2", getmant_ps512_2, 0},
    {"range_ps512_3", range_ps512_3, 0},
    {"getmant_ps512_3", getmant_ps512_3, 0},
    {"range_ps512_4", range_ps512_4, 0},
    {"getmant_ps512_4", getmant_ps512_4, 0},
    {"range_ps512_5", range_ps512_5, 0},
    {"getmant_ps512_5", getmant_ps512_5, 0},
    {"range_ps512_6", range_ps512_6, 0},
    {"getmant_ps512_6", getmant_ps512_6, 0},
    {"range_ps512_7", range_ps512_7, 0},
    {"getmant_ps512_7", getmant_ps512_7, 0},
    {"range_ps512_8", range_ps512_8, 0},
    {"getmant_ps512_8", getmant_ps512_8, 0},
    {"range_ps512_9", range_ps512_9, 0},
    {"getmant_ps512_9", getmant_ps512_9, 0},
    {"range_ps512_10", range_ps512_10, 0},
    {"getmant_ps512_10", getmant_ps512_10, 0},
    {"range_ps512_11", range_ps512_11, 0},
    {"getmant_ps512_11", getmant_ps512_11, 0},
    {"range_ps512_12", range_ps512_12, 0},
    {"getmant_ps512_12", getmant_ps512_12, 0},
    {"range_ps512_13", range_ps512_13, 0},
    {"getmant_ps512_13", getmant_ps512_13, 0},
    {"range_ps512_14", range_ps512_14, 0},
    {"getmant_ps512_14", getmant_ps512_14, 0},
    {"range_ps512_15", range_ps512_15, 0},
    {"getmant_ps512_15", getmant_ps512_15, 0},
    {"getexp_ps512", getexp_ps512, 0},
    {"scalef_ps512", scalef_ps512, 0},
    {"fixupimm_ps512", fixupimm_ps512, 0},
    {"fixupimmz_ps512", fixupimmz_ps512, 0},
    {"fpclass_ps512_01", fpclass_ps512_01, 0},
    {"fpclass_ps512_02", fpclass_ps512_02, 0},
    {"fpclass_ps512_04", fpclass_ps512_04, 0},
    {"fpclass_ps512_08", fpclass_ps512_08, 0},
    {"fpclass_ps512_10", fpclass_ps512_10, 0},
    {"fpclass_ps512_20", fpclass_ps512_20, 0},
    {"fpclass_ps512_40", fpclass_ps512_40, 0},
    {"fpclass_ps512_80", fpclass_ps512_80, 0},
    {"fpclass_ps512_5a", fpclass_ps512_5a, 0},
    {"fpclass_ps512_a5", fpclass_ps512_a5, 0},
    {"scalef_ps512_cur", scalef_ps512_cur, 0},
    {"scalef_ps512_rn", scalef_ps512_rn, 0},
    {"scalef_ps512_rd", scalef_ps512_rd, 0},
    {"scalef_ps512_ru", scalef_ps512_ru, 0},
    {"scalef_ps512_rz", scalef_ps512_rz, 0},
    {"rndscale_ps512_sae", rndscale_ps512_sae, 0},
    {"reduce_ps512_sae", reduce_ps512_sae, 0},
    {"range_ps512_sae", range_ps512_sae, 0},
    {"getexp_ps512_sae", getexp_ps512_sae, 0},
    {"getmant_ps512_sae", getmant_ps512_sae, 0},
    {"fixupimm_ps512_sae", fixupimm_ps512_sae, 0},
    {"rndscale_ss_00", rndscale_ss_00, 0},
    {"reduce_ss_00", reduce_ss_00, 0},
    {"rndscale_ss_01", rndscale_ss_01, 0},
    {"reduce_ss_01", reduce_ss_01, 0},
    {"rndscale_ss_12", rndscale_ss_12, 0},
    {"reduce_ss_12", reduce_ss_12, 0},
    {"rndscale_ss_14", rndscale_ss_14, 0},
    {"reduce_ss_14", reduce_ss_14, 0},
    {"rndscale_ss_f3", rndscale_ss_f3, 0},
    {"reduce_ss_f3", reduce_ss_f3, 0},
    {"range_ss_0", range_ss_0, 0},
    {"getmant_ss_0", getmant_ss_0, 0},
    {"range_ss_1", range_ss_1, 0},
    {"getmant_ss_1", getmant_ss_1, 0},
    {"range_ss_2", range_ss_2, 0},
    {"getmant_ss_2", getmant_ss_2, 0},
    {"range_ss_3", range_ss_3, 0},
    {"getmant_ss_3", getmant_ss_3, 0},
    {"range_ss_5", range_ss_5, 0},
    {"getmant_ss_5", getmant_ss_5, 0},
    {"range_ss_10", range_ss_10, 0},
    {"getmant_ss_10", getmant_ss_10, 0},
    {"range_ss_15", range_ss_15, 0},
    {"getmant_ss_15", getmant_ss_15, 0},
    {"getexp_ss", getexp_ss, 0},
    {"scalef_ss_cur", scalef_ss_cur, 0},
    {"scalef_ss_rn", scalef_ss_rn, 0},
    {"scalef_ss_rd", scalef_ss_rd, 0},
    {"scalef_ss_ru", scalef_ss_ru, 0},
    {"scalef_ss_rz", scalef_ss_rz, 0},
    {"fixupimm_ss", fixupimm_ss, 0},
    {"fixupimmz_ss", fixupimmz_ss, 0},
    {"fpclass_ss_01", fpclass_ss_01, 0},
    {"fpclass_ss_02", fpclass_ss_02, 0},
    {"fpclass_ss_04", fpclass_ss_04, 0},
    {"fpclass_ss_08", fpclass_ss_08, 0},
    {"fpclass_ss_10", fpclass_ss_10, 0},
    {"fpclass_ss_20", fpclass_ss_20, 0},
    {"fpclass_ss_40", fpclass_ss_40, 0},
    {"fpclass_ss_80", fpclass_ss_80, 0},
    {"fpclass_ss_5a", fpclass_ss_5a, 0},
    {"fpclass_ss_a5", fpclass_ss_a5, 0},
    {"rndscale_pd128_00", rndscale_pd128_00, 1},
    {"reduce_pd128_00", reduce_pd128_00, 1},
    {"rndscale_pd128_01", rndscale_pd128_01, 1},
    {"reduce_pd128_01", reduce_pd128_01, 1},
    {"rndscale_pd128_02", rndscale_pd128_02, 1},
    {"reduce_pd128_02", reduce_pd128_02, 1},
    {"rndscale_pd128_03", rndscale_pd128_03, 1},
    {"reduce_pd128_03", reduce_pd128_03, 1},
    {"rndscale_pd128_04", rndscale_pd128_04, 1},
    {"reduce_pd128_04", reduce_pd128_04, 1},
    {"rndscale_pd128_10", rndscale_pd128_10, 1},
    {"reduce_pd128_10", reduce_pd128_10, 1},
    {"rndscale_pd128_11", rndscale_pd128_11, 1},
    {"reduce_pd128_11", reduce_pd128_11, 1},
    {"rndscale_pd128_12", rndscale_pd128_12, 1},
    {"reduce_pd128_12", reduce_pd128_12, 1},
    {"rndscale_pd128_13", rndscale_pd128_13, 1},
    {"reduce_pd128_13", reduce_pd128_13, 1},
    {"rndscale_pd128_14", rndscale_pd128_14, 1},
    {"reduce_pd128_14", reduce_pd128_14, 1},
    {"rndscale_pd128_42", rndscale_pd128_42, 1},
    {"reduce_pd128_42", reduce_pd128_42, 1},
    {"rndscale_pd128_74", rndscale_pd128_74, 1},
    {"reduce_pd128_74", reduce_pd128_74, 1},
    {"rndscale_pd128_f1", rndscale_pd128_f1, 1},
    {"reduce_pd128_f1", reduce_pd128_f1, 1},
    {"rndscale_pd128_f2", rndscale_pd128_f2, 1},
    {"reduce_pd128_f2", reduce_pd128_f2, 1},
    {"rndscale_pd128_08", rndscale_pd128_08, 1},
    {"reduce_pd128_08", reduce_pd128_08, 1},
    {"rndscale_pd128_fb", rndscale_pd128_fb, 1},
    {"reduce_pd128_fb", reduce_pd128_fb, 1},
    {"range_pd128_0", range_pd128_0, 1},
    {"getmant_pd128_0", getmant_pd128_0, 1},
    {"range_pd128_1", range_pd128_1, 1},
    {"getmant_pd128_1", getmant_pd128_1, 1},
    {"range_pd128_2", range_pd128_2, 1},
    {"getmant_pd128_2", getmant_pd128_2, 1},
    {"range_pd128_3", range_pd128_3, 1},
    {"getmant_pd128_3", getmant_pd128_3, 1},
    {"range_pd128_4", range_pd128_4, 1},
    {"getmant_pd128_4", getmant_pd128_4, 1},
    {"range_pd128_5", range_pd128_5, 1},
    {"getmant_pd128_5", getmant_pd128_5, 1},
    {"range_pd128_6", range_pd128_6, 1},
    {"getmant_pd128_6", getmant_pd128_6, 1},
    {"range_pd128_7", range_pd128_7, 1},
    {"getmant_pd128_7", getmant_pd128_7, 1},
    {"range_pd128_8", range_pd128_8, 1},
    {"getmant_pd128_8", getmant_pd128_8, 1},
    {"range_pd128_9", range_pd128_9, 1},
    {"getmant_pd128_9", getmant_pd128_9, 1},
    {"range_pd128_10", range_pd128_10, 1},
    {"getmant_pd128_10", getmant_pd128_10, 1},
    {"range_pd128_11", range_pd128_11, 1},
    {"getmant_pd128_11", getmant_pd128_11, 1},
    {"range_pd128_12", range_pd128_12, 1},
    {"getmant_pd128_12", getmant_pd128_12, 1},
    {"range_pd128_13", range_pd128_13, 1},
    {"getmant_pd128_13", getmant_pd128_13, 1},
    {"range_pd128_14", range_pd128_14, 1},
    {"getmant_pd128_14", getmant_pd128_14, 1},
    {"range_pd128_15", range_pd128_15, 1},
    {"getmant_pd128_15", getmant_pd128_15, 1},
    {"getexp_pd128", getexp_pd128, 1},
    {"scalef_pd128", scalef_pd128, 1},
    {"fixupimm_pd128", fixupimm_pd128, 1},
    {"fixupimmz_pd128", fixupimmz_pd128, 1},
    {"fpclass_pd128_01", fpclass_pd128_01, 1},
    {"fpclass_pd128_02", fpclass_pd128_02, 1},
    {"fpclass_pd128_04", fpclass_pd128_04, 1},
    {"fpclass_pd128_08", fpclass_pd128_08, 1},
    {"fpclass_pd128_10", fpclass_pd128_10, 1},
    {"fpclass_pd128_20", fpclass_pd128_20, 1},
    {"fpclass_pd128_40", fpclass_pd128_40, 1},
    {"fpclass_pd128_80", fpclass_pd128_80, 1},
    {"fpclass_pd128_5a", fpclass_pd128_5a, 1},
    {"fpclass_pd128_a5", fpclass_pd128_a5, 1},
    {"rndscale_pd256_00", rndscale_pd256_00, 1},
    {"reduce_pd256_00", reduce_pd256_00, 1},
    {"rndscale_pd256_01", rndscale_pd256_01, 1},
    {"reduce_pd256_01", reduce_pd256_01, 1},
    {"rndscale_pd256_02", rndscale_pd256_02, 1},
    {"reduce_pd256_02", reduce_pd256_02, 1},
    {"rndscale_pd256_03", rndscale_pd256_03, 1},
    {"reduce_pd256_03", reduce_pd256_03, 1},
    {"rndscale_pd256_04", rndscale_pd256_04, 1},
    {"reduce_pd256_04", reduce_pd256_04, 1},
    {"rndscale_pd256_10", rndscale_pd256_10, 1},
    {"reduce_pd256_10", reduce_pd256_10, 1},
    {"rndscale_pd256_11", rndscale_pd256_11, 1},
    {"reduce_pd256_11", reduce_pd256_11, 1},
    {"rndscale_pd256_12", rndscale_pd256_12, 1},
    {"reduce_pd256_12", reduce_pd256_12, 1},
    {"rndscale_pd256_13", rndscale_pd256_13, 1},
    {"reduce_pd256_13", reduce_pd256_13, 1},
    {"rndscale_pd256_14", rndscale_pd256_14, 1},
    {"reduce_pd256_14", reduce_pd256_14, 1},
    {"rndscale_pd256_42", rndscale_pd256_42, 1},
    {"reduce_pd256_42", reduce_pd256_42, 1},
    {"rndscale_pd256_74", rndscale_pd256_74, 1},
    {"reduce_pd256_74", reduce_pd256_74, 1},
    {"rndscale_pd256_f1", rndscale_pd256_f1, 1},
    {"reduce_pd256_f1", reduce_pd256_f1, 1},
    {"rndscale_pd256_f2", rndscale_pd256_f2, 1},
    {"reduce_pd256_f2", reduce_pd256_f2, 1},
    {"rndscale_pd256_08", rndscale_pd256_08, 1},
    {"reduce_pd256_08", reduce_pd256_08, 1},
    {"rndscale_pd256_fb", rndscale_pd256_fb, 1},
    {"reduce_pd256_fb", reduce_pd256_fb, 1},
    {"range_pd256_0", range_pd256_0, 1},
    {"getmant_pd256_0", getmant_pd256_0, 1},
    {"range_pd256_1", range_pd256_1, 1},
    {"getmant_pd256_1", getmant_pd256_1, 1},
    {"range_pd256_2", range_pd256_2, 1},
    {"getmant_pd256_2", getmant_pd256_2, 1},
    {"range_pd256_3", range_pd256_3, 1},
    {"getmant_pd256_3", getmant_pd256_3, 1},
    {"range_pd256_4", range_pd256_4, 1},
    {"getmant_pd256_4", getmant_pd256_4, 1},
    {"range_pd256_5", range_pd256_5, 1},
    {"getmant_pd256_5", getmant_pd256_5, 1},
    {"range_pd256_6", range_pd256_6, 1},
    {"getmant_pd256_6", getmant_pd256_6, 1},
    {"range_pd256_7", range_pd256_7, 1},
    {"getmant_pd256_7", getmant_pd256_7, 1},
    {"range_pd256_8", range_pd256_8, 1},
    {"getmant_pd256_8", getmant_pd256_8, 1},
    {"range_pd256_9", range_pd256_9, 1},
    {"getmant_pd256_9", getmant_pd256_9, 1},
    {"range_pd256_10", range_pd256_10, 1},
    {"getmant_pd256_10", getmant_pd256_10, 1},
    {"range_pd256_11", range_pd256_11, 1},
    {"getmant_pd256_11", getmant_pd256_11, 1},
    {"range_pd256_12", range_pd256_12, 1},
    {"getmant_pd256_12", getmant_pd256_12, 1},
    {"range_pd256_13", range_pd256_13, 1},
    {"getmant_pd256_13", getmant_pd256_13, 1},
    {"range_pd256_14", range_pd256_14, 1},
    {"getmant_pd256_14", getmant_pd256_14, 1},
    {"range_pd256_15", range_pd256_15, 1},
    {"getmant_pd256_15", getmant_pd256_15, 1},
    {"getexp_pd256", getexp_pd256, 1},
    {"scalef_pd256", scalef_pd256, 1},
    {"fixupimm_pd256", fixupimm_pd256, 1},
    {"fixupimmz_pd256", fixupimmz_pd256, 1},
    {"fpclass_pd256_01", fpclass_pd256_01, 1},
    {"fpclass_pd256_02", fpclass_pd256_02, 1},
    {"fpclass_pd256_04", fpclass_pd256_04, 1},
    {"fpclass_pd256_08", fpclass_pd256_08, 1},
    {"fpclass_pd256_10", fpclass_pd256_10, 1},
    {"fpclass_pd256_20", fpclass_pd256_20, 1},
    {"fpclass_pd256_40", fpclass_pd256_40, 1},
    {"fpclass_pd256_80", fpclass_pd256_80, 1},
    {"fpclass_pd256_5a", fpclass_pd256_5a, 1},
    {"fpclass_pd256_a5", fpclass_pd256_a5, 1},
    {"rndscale_pd512_00", rndscale_pd512_00, 1},
    {"reduce_pd512_00", reduce_pd512_00, 1},
    {"rndscale_pd512_01", rndscale_pd512_01, 1},
    {"reduce_pd512_01", reduce_pd512_01, 1},
    {"rndscale_pd512_02", rndscale_pd512_02, 1},
    {"reduce_pd512_02", reduce_pd512_02, 1},
    {"rndscale_pd512_03", rndscale_pd512_03, 1},
    {"reduce_pd512_03", reduce_pd512_03, 1},
    {"rndscale_pd512_04", rndscale_pd512_04, 1},
    {"reduce_pd512_04", reduce_pd512_04, 1},
    {"rndscale_pd512_10", rndscale_pd512_10, 1},
    {"reduce_pd512_10", reduce_pd512_10, 1},
    {"rndscale_pd512_11", rndscale_pd512_11, 1},
    {"reduce_pd512_11", reduce_pd512_11, 1},
    {"rndscale_pd512_12", rndscale_pd512_12, 1},
    {"reduce_pd512_12", reduce_pd512_12, 1},
    {"rndscale_pd512_13", rndscale_pd512_13, 1},
    {"reduce_pd512_13", reduce_pd512_13, 1},
    {"rndscale_pd512_14", rndscale_pd512_14, 1},
    {"reduce_pd512_14", reduce_pd512_14, 1},
    {"rndscale_pd512_42", rndscale_pd512_42, 1},
    {"reduce_pd512_42", reduce_pd512_42, 1},
    {"rndscale_pd512_74", rndscale_pd512_74, 1},
    {"reduce_pd512_74", reduce_pd512_74, 1},
    {"rndscale_pd512_f1", rndscale_pd512_f1, 1},
    {"reduce_pd512_f1", reduce_pd512_f1, 1},
    {"rndscale_pd512_f2", rndscale_pd512_f2, 1},
    {"reduce_pd512_f2", reduce_pd512_f2, 1},
    {"rndscale_pd512_08", rndscale_pd512_08, 1},
    {"reduce_pd512_08", reduce_pd512_08, 1},
    {"rndscale_pd512_fb", rndscale_pd512_fb, 1},
    {"reduce_pd512_fb", reduce_pd512_fb, 1},
    {"range_pd512_0", range_pd512_0, 1},
    {"getmant_pd512_0", getmant_pd512_0, 1},
    {"range_pd512_1", range_pd512_1, 1},
    {"getmant_pd512_1", getmant_pd512_1, 1},
    {"range_pd512_2", range_pd512_2, 1},
    {"getmant_pd512_2", getmant_pd512_2, 1},
    {"range_pd512_3", range_pd512_3, 1},
    {"getmant_pd512_3", getmant_pd512_3, 1},
    {"range_pd512_4", range_pd512_4, 1},
    {"getmant_pd512_4", getmant_pd512_4, 1},
    {"range_pd512_5", range_pd512_5, 1},
    {"getmant_pd512_5", getmant_pd512_5, 1},
    {"range_pd512_6", range_pd512_6, 1},
    {"getmant_pd512_6", getmant_pd512_6, 1},
    {"range_pd512_7", range_pd512_7, 1},
    {"getmant_pd512_7", getmant_pd512_7, 1},
    {"range_pd512_8", range_pd512_8, 1},
    {"getmant_pd512_8", getmant_pd512_8, 1},
    {"range_pd512_9", range_pd512_9, 1},
    {"getmant_pd512_9", getmant_pd512_9, 1},
    {"range_pd512_10", range_pd512_10, 1},
    {"getmant_pd512_10", getmant_pd512_10, 1},
    {"range_pd512_11", range_pd512_11, 1},
    {"getmant_pd512_11", getmant_pd512_11, 1},
    {"range_pd512_12", range_pd512_12, 1},
    {"getmant_pd512_12", getmant_pd512_12, 1},
    {"range_pd512_13", range_pd512_13, 1},
    {"getmant_pd512_13", getmant_pd512_13, 1},
    {"range_pd512_14", range_pd512_14, 1},
    {"getmant_pd512_14", getmant_pd512_14, 1},
    {"range_pd512_15", range_pd512_15, 1},
    {"getmant_pd512_15", getmant_pd512_15, 1},
    {"getexp_pd512", getexp_pd512, 1},
    {"scalef_pd512", scalef_pd512, 1},
    {"fixupimm_pd512", fixupimm_pd512, 1},
    {"fixupimmz_pd512", fixupimmz_pd512, 1},
    {"fpclass_pd512_01", fpclass_pd512_01, 1},
    {"fpclass_pd512_02", fpclass_pd512_02, 1},
    {"fpclass_pd512_04", fpclass_pd512_04, 1},
    {"fpclass_pd512_08", fpclass_pd512_08, 1},
    {"fpclass_pd512_10", fpclass_pd512_10, 1},
    {"fpclass_pd512_20", fpclass_pd512_20, 1},
    {"fpclass_pd512_40", fpclass_pd512_40, 1},
    {"fpclass_pd512_80", fpclass_pd512_80, 1},
    {"fpclass_pd512_5a", fpclass_pd512_5a, 1},
    {"fpclass_pd512_a5", fpclass_pd512_a5, 1},
    {"scalef_pd512_cur", scalef_pd512_cur, 1},
    {"scalef_pd512_rn", scalef_pd512_rn, 1},
    {"scalef_pd512_rd", scalef_pd512_rd, 1},
    {"scalef_pd512_ru", scalef_pd512_ru, 1},
    {"scalef_pd512_rz", scalef_pd512_rz, 1},
    {"rndscale_pd512_sae", rndscale_pd512_sae, 1},
    {"reduce_pd512_sae", reduce_pd512_sae, 1},
    {"range_pd512_sae", range_pd512_sae, 1},
    {"getexp_pd512_sae", getexp_pd512_sae, 1},
    {"getmant_pd512_sae", getmant_pd512_sae, 1},
    {"fixupimm_pd512_sae", fixupimm_pd512_sae, 1},
    {"rndscale_sd_00", rndscale_sd_00, 1},
    {"reduce_sd_00", reduce_sd_00, 1},
    {"rndscale_sd_01", rndscale_sd_01, 1},
    {"reduce_sd_01", reduce_sd_01, 1},
    {"rndscale_sd_12", rndscale_sd_12, 1},
    {"reduce_sd_12", reduce_sd_12, 1},
    {"rndscale_sd_14", rndscale_sd_14, 1},
    {"reduce_sd_14", reduce_sd_14, 1},
    {"rndscale_sd_f3", rndscale_sd_f3, 1},
    {"reduce_sd_f3", reduce_sd_f3, 1},
    {"range_sd_0", range_sd_0, 1},
    {"getmant_sd_0", getmant_sd_0, 1},
    {"range_sd_1", range_sd_1, 1},
    {"getmant_sd_1", getmant_sd_1, 1},
    {"range_sd_2", range_sd_2, 1},
    {"getmant_sd_2", getmant_sd_2, 1},
    {"range_sd_3", range_sd_3, 1},
    {"getmant_sd_3", getmant_sd_3, 1},
    {"range_sd_5", range_sd_5, 1},
    {"getmant_sd_5", getmant_sd_5, 1},
    {"range_sd_10", range_sd_10, 1},
    {"getmant_sd_10", getmant_sd_10, 1},
    {"range_sd_15", range_sd_15, 1},
    {"getmant_sd_15", getmant_sd_15, 1},
    {"getexp_sd", getexp_sd, 1},
    {"scalef_sd_cur", scalef_sd_cur, 1},
    {"scalef_sd_rn", scalef_sd_rn, 1},
    {"scalef_sd_rd", scalef_sd_rd, 1},
    {"scalef_sd_ru", scalef_sd_ru, 1},
    {"scalef_sd_rz", scalef_sd_rz, 1},
    {"fixupimm_sd", fixupimm_sd, 1},
    {"fixupimmz_sd", fixupimmz_sd, 1},
    {"fpclass_sd_01", fpclass_sd_01, 1},
    {"fpclass_sd_02", fpclass_sd_02, 1},
    {"fpclass_sd_04", fpclass_sd_04, 1},
    {"fpclass_sd_08", fpclass_sd_08, 1},
    {"fpclass_sd_10", fpclass_sd_10, 1},
    {"fpclass_sd_20", fpclass_sd_20, 1},
    {"fpclass_sd_40", fpclass_sd_40, 1},
    {"fpclass_sd_80", fpclass_sd_80, 1},
    {"fpclass_sd_5a", fpclass_sd_5a, 1},
    {"fpclass_sd_a5", fpclass_sd_a5, 1}};
int main(void) {
  run_ops(ops, COUNTOF(ops), 60, prep_special);
  return 0;
}
