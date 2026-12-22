// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Add, sub, mul, div, sqrt, min, max with embedded rounding / SAE; scalar compares.
#include "float512_common.h"
VOP(add_ps512_cur, __m512, _mm512_add_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(add_ss_cur, __m128, _mm_mask_add_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(add_ss_z_cur, __m128, _mm_maskz_add_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(add_ps512_rn, __m512, _mm512_add_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(add_ss_rn, __m128, _mm_mask_add_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(add_ps512_rd, __m512, _mm512_add_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(add_ss_rd, __m128, _mm_mask_add_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(add_ps512_ru, __m512, _mm512_add_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(add_ss_ru, __m128, _mm_mask_add_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(add_ss_z_ru, __m128, _mm_maskz_add_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(add_ps512_rz, __m512, _mm512_add_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(add_ss_rz, __m128, _mm_mask_add_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(sub_ps512_cur, __m512, _mm512_sub_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(sub_ss_cur, __m128, _mm_mask_sub_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(sub_ss_z_cur, __m128, _mm_maskz_sub_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(sub_ps512_rn, __m512, _mm512_sub_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(sub_ss_rn, __m128, _mm_mask_sub_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(sub_ps512_rd, __m512, _mm512_sub_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(sub_ss_rd, __m128, _mm_mask_sub_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(sub_ps512_ru, __m512, _mm512_sub_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(sub_ss_ru, __m128, _mm_mask_sub_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(sub_ss_z_ru, __m128, _mm_maskz_sub_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(sub_ps512_rz, __m512, _mm512_sub_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(sub_ss_rz, __m128, _mm_mask_sub_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(mul_ps512_cur, __m512, _mm512_mul_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(mul_ss_cur, __m128, _mm_mask_mul_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(mul_ss_z_cur, __m128, _mm_maskz_mul_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(mul_ps512_rn, __m512, _mm512_mul_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(mul_ss_rn, __m128, _mm_mask_mul_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(mul_ps512_rd, __m512, _mm512_mul_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(mul_ss_rd, __m128, _mm_mask_mul_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(mul_ps512_ru, __m512, _mm512_mul_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(mul_ss_ru, __m128, _mm_mask_mul_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(mul_ss_z_ru, __m128, _mm_maskz_mul_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(mul_ps512_rz, __m512, _mm512_mul_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(mul_ss_rz, __m128, _mm_mask_mul_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(div_ps512_cur, __m512, _mm512_div_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(div_ss_cur, __m128, _mm_mask_div_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(div_ss_z_cur, __m128, _mm_maskz_div_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(div_ps512_rn, __m512, _mm512_div_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(div_ss_rn, __m128, _mm_mask_div_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(div_ps512_rd, __m512, _mm512_div_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 9))
VOP(div_ss_rd, __m128, _mm_mask_div_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(div_ps512_ru, __m512, _mm512_div_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 10))
VOP(div_ss_ru, __m128, _mm_mask_div_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(div_ss_z_ru, __m128, _mm_maskz_div_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(div_ps512_rz, __m512, _mm512_div_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 11))
VOP(div_ss_rz, __m128, _mm_mask_div_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(sqrt_ps512_cur, __m512, _mm512_sqrt_round_ps(IN(__m512, &a->zs), 4))
VOP(sqrt_ps512_rn, __m512, _mm512_sqrt_round_ps(IN(__m512, &a->zs), 8))
VOP(sqrt_ss_rn, __m128, _mm_mask_sqrt_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(sqrt_ps512_rd, __m512, _mm512_sqrt_round_ps(IN(__m512, &a->zs), 9))
VOP(sqrt_ss_rd, __m128, _mm_mask_sqrt_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9))
VOP(sqrt_ps512_ru, __m512, _mm512_sqrt_round_ps(IN(__m512, &a->zs), 10))
VOP(sqrt_ss_ru, __m128, _mm_mask_sqrt_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(sqrt_ss_z_ru, __m128, _mm_maskz_sqrt_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10))
VOP(sqrt_ps512_rz, __m512, _mm512_sqrt_round_ps(IN(__m512, &a->zs), 11))
VOP(sqrt_ss_rz, __m128, _mm_mask_sqrt_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11))
VOP(max_ps512_cur, __m512, _mm512_max_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(max_ss_cur, __m128, _mm_mask_max_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(max_ss_z_cur, __m128, _mm_maskz_max_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(max_ps512_sae, __m512, _mm512_max_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(max_ss_sae, __m128, _mm_mask_max_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(min_ps512_cur, __m512, _mm512_min_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 4))
VOP(min_ss_cur, __m128, _mm_mask_min_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(min_ss_z_cur, __m128, _mm_maskz_min_round_ss(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4))
VOP(min_ps512_sae, __m512, _mm512_min_round_ps(IN(__m512, &a->zs), IN(__m512, &b->zs), 8))
VOP(min_ss_sae, __m128, _mm_mask_min_round_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8))
VOP(cmp_ss_0, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 0, 8))
VOP(comi_ss_0, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 0, 4))
VOP(cmp_ss_1, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 1, 4))
VOP(comi_ss_1, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 1, 4))
VOP(cmp_ss_2, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 2, 8))
VOP(comi_ss_2, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 2, 8))
VOP(cmp_ss_3, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 3, 4))
VOP(comi_ss_3, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 3, 8))
VOP(cmp_ss_4, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 4, 8))
VOP(comi_ss_4, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 4, 4))
VOP(cmp_ss_5, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 5, 4))
VOP(comi_ss_5, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 5, 4))
VOP(cmp_ss_6, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 6, 8))
VOP(comi_ss_6, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 6, 8))
VOP(cmp_ss_7, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 7, 4))
VOP(comi_ss_7, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 7, 8))
VOP(cmp_ss_8, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 8, 8))
VOP(comi_ss_8, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 8, 4))
VOP(cmp_ss_9, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 9, 4))
VOP(comi_ss_9, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 9, 4))
VOP(cmp_ss_10, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 10, 8))
VOP(comi_ss_10, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 10, 8))
VOP(cmp_ss_11, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 11, 4))
VOP(comi_ss_11, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 11, 8))
VOP(cmp_ss_12, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 12, 8))
VOP(comi_ss_12, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 12, 4))
VOP(cmp_ss_13, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 13, 4))
VOP(comi_ss_13, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 13, 4))
VOP(cmp_ss_14, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 14, 8))
VOP(comi_ss_14, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 14, 8))
VOP(cmp_ss_15, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 15, 4))
VOP(comi_ss_15, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 15, 8))
VOP(cmp_ss_16, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 16, 8))
VOP(comi_ss_16, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 16, 4))
VOP(cmp_ss_17, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 17, 4))
VOP(comi_ss_17, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 17, 4))
VOP(cmp_ss_18, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 18, 8))
VOP(comi_ss_18, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 18, 8))
VOP(cmp_ss_19, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 19, 4))
VOP(comi_ss_19, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 19, 8))
VOP(cmp_ss_20, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 20, 8))
VOP(comi_ss_20, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 20, 4))
VOP(cmp_ss_21, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 21, 4))
VOP(comi_ss_21, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 21, 4))
VOP(cmp_ss_22, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 22, 8))
VOP(comi_ss_22, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 22, 8))
VOP(cmp_ss_23, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 23, 4))
VOP(comi_ss_23, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 23, 8))
VOP(cmp_ss_24, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 24, 8))
VOP(comi_ss_24, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 24, 4))
VOP(cmp_ss_25, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 25, 4))
VOP(comi_ss_25, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 25, 4))
VOP(cmp_ss_26, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 26, 8))
VOP(comi_ss_26, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 26, 8))
VOP(cmp_ss_27, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 27, 4))
VOP(comi_ss_27, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 27, 8))
VOP(cmp_ss_28, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 28, 8))
VOP(comi_ss_28, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 28, 4))
VOP(cmp_ss_29, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 29, 4))
VOP(comi_ss_29, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 29, 4))
VOP(cmp_ss_30, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 30, 8))
VOP(comi_ss_30, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 30, 8))
VOP(cmp_ss_31, __mmask8, _mm_mask_cmp_round_ss_mask(m, IN(__m128, &a->xs), IN(__m128, &b->xs), 31, 4))
VOP(comi_ss_31, int, _mm_comi_round_ss(IN(__m128, &a->xs), IN(__m128, &b->xs), 31, 8))
VOP(add_pd512_cur, __m512d, _mm512_add_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(add_sd_cur, __m128d, _mm_mask_add_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(add_sd_z_cur, __m128d, _mm_maskz_add_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(add_pd512_rn, __m512d, _mm512_add_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(add_sd_rn, __m128d, _mm_mask_add_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(add_pd512_rd, __m512d, _mm512_add_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(add_sd_rd, __m128d, _mm_mask_add_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(add_pd512_ru, __m512d, _mm512_add_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(add_sd_ru, __m128d, _mm_mask_add_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(add_sd_z_ru, __m128d, _mm_maskz_add_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(add_pd512_rz, __m512d, _mm512_add_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(add_sd_rz, __m128d, _mm_mask_add_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(sub_pd512_cur, __m512d, _mm512_sub_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(sub_sd_cur, __m128d, _mm_mask_sub_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(sub_sd_z_cur, __m128d, _mm_maskz_sub_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(sub_pd512_rn, __m512d, _mm512_sub_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(sub_sd_rn, __m128d, _mm_mask_sub_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(sub_pd512_rd, __m512d, _mm512_sub_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(sub_sd_rd, __m128d, _mm_mask_sub_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(sub_pd512_ru, __m512d, _mm512_sub_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(sub_sd_ru, __m128d, _mm_mask_sub_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(sub_sd_z_ru, __m128d, _mm_maskz_sub_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(sub_pd512_rz, __m512d, _mm512_sub_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(sub_sd_rz, __m128d, _mm_mask_sub_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(mul_pd512_cur, __m512d, _mm512_mul_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(mul_sd_cur, __m128d, _mm_mask_mul_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(mul_sd_z_cur, __m128d, _mm_maskz_mul_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(mul_pd512_rn, __m512d, _mm512_mul_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(mul_sd_rn, __m128d, _mm_mask_mul_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(mul_pd512_rd, __m512d, _mm512_mul_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(mul_sd_rd, __m128d, _mm_mask_mul_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(mul_pd512_ru, __m512d, _mm512_mul_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(mul_sd_ru, __m128d, _mm_mask_mul_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(mul_sd_z_ru, __m128d, _mm_maskz_mul_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(mul_pd512_rz, __m512d, _mm512_mul_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(mul_sd_rz, __m128d, _mm_mask_mul_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(div_pd512_cur, __m512d, _mm512_div_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(div_sd_cur, __m128d, _mm_mask_div_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(div_sd_z_cur, __m128d, _mm_maskz_div_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(div_pd512_rn, __m512d, _mm512_div_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(div_sd_rn, __m128d, _mm_mask_div_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(div_pd512_rd, __m512d, _mm512_div_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 9))
VOP(div_sd_rd, __m128d, _mm_mask_div_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(div_pd512_ru, __m512d, _mm512_div_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 10))
VOP(div_sd_ru, __m128d, _mm_mask_div_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(div_sd_z_ru, __m128d, _mm_maskz_div_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(div_pd512_rz, __m512d, _mm512_div_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 11))
VOP(div_sd_rz, __m128d, _mm_mask_div_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(sqrt_pd512_cur, __m512d, _mm512_sqrt_round_pd(IN(__m512d, &a->zd), 4))
VOP(sqrt_pd512_rn, __m512d, _mm512_sqrt_round_pd(IN(__m512d, &a->zd), 8))
VOP(sqrt_sd_rn, __m128d, _mm_mask_sqrt_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(sqrt_pd512_rd, __m512d, _mm512_sqrt_round_pd(IN(__m512d, &a->zd), 9))
VOP(sqrt_sd_rd, __m128d, _mm_mask_sqrt_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9))
VOP(sqrt_pd512_ru, __m512d, _mm512_sqrt_round_pd(IN(__m512d, &a->zd), 10))
VOP(sqrt_sd_ru, __m128d, _mm_mask_sqrt_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(sqrt_sd_z_ru, __m128d, _mm_maskz_sqrt_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10))
VOP(sqrt_pd512_rz, __m512d, _mm512_sqrt_round_pd(IN(__m512d, &a->zd), 11))
VOP(sqrt_sd_rz, __m128d, _mm_mask_sqrt_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11))
VOP(max_pd512_cur, __m512d, _mm512_max_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(max_sd_cur, __m128d, _mm_mask_max_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(max_sd_z_cur, __m128d, _mm_maskz_max_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(max_pd512_sae, __m512d, _mm512_max_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(max_sd_sae, __m128d, _mm_mask_max_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(min_pd512_cur, __m512d, _mm512_min_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 4))
VOP(min_sd_cur, __m128d, _mm_mask_min_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(min_sd_z_cur, __m128d, _mm_maskz_min_round_sd(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4))
VOP(min_pd512_sae, __m512d, _mm512_min_round_pd(IN(__m512d, &a->zd), IN(__m512d, &b->zd), 8))
VOP(min_sd_sae, __m128d, _mm_mask_min_round_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8))
VOP(cmp_sd_0, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0, 8))
VOP(comi_sd_0, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 0, 4))
VOP(cmp_sd_1, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1, 4))
VOP(comi_sd_1, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 1, 4))
VOP(cmp_sd_2, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 2, 8))
VOP(comi_sd_2, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 2, 8))
VOP(cmp_sd_3, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 3, 4))
VOP(comi_sd_3, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 3, 8))
VOP(cmp_sd_4, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4, 8))
VOP(comi_sd_4, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 4, 4))
VOP(cmp_sd_5, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 5, 4))
VOP(comi_sd_5, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 5, 4))
VOP(cmp_sd_6, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 6, 8))
VOP(comi_sd_6, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 6, 8))
VOP(cmp_sd_7, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 7, 4))
VOP(comi_sd_7, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 7, 8))
VOP(cmp_sd_8, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8, 8))
VOP(comi_sd_8, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 8, 4))
VOP(cmp_sd_9, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9, 4))
VOP(comi_sd_9, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 9, 4))
VOP(cmp_sd_10, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10, 8))
VOP(comi_sd_10, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 10, 8))
VOP(cmp_sd_11, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11, 4))
VOP(comi_sd_11, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 11, 8))
VOP(cmp_sd_12, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 12, 8))
VOP(comi_sd_12, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 12, 4))
VOP(cmp_sd_13, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 13, 4))
VOP(comi_sd_13, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 13, 4))
VOP(cmp_sd_14, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 14, 8))
VOP(comi_sd_14, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 14, 8))
VOP(cmp_sd_15, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 15, 4))
VOP(comi_sd_15, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 15, 8))
VOP(cmp_sd_16, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 16, 8))
VOP(comi_sd_16, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 16, 4))
VOP(cmp_sd_17, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 17, 4))
VOP(comi_sd_17, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 17, 4))
VOP(cmp_sd_18, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 18, 8))
VOP(comi_sd_18, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 18, 8))
VOP(cmp_sd_19, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 19, 4))
VOP(comi_sd_19, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 19, 8))
VOP(cmp_sd_20, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 20, 8))
VOP(comi_sd_20, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 20, 4))
VOP(cmp_sd_21, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 21, 4))
VOP(comi_sd_21, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 21, 4))
VOP(cmp_sd_22, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 22, 8))
VOP(comi_sd_22, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 22, 8))
VOP(cmp_sd_23, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 23, 4))
VOP(comi_sd_23, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 23, 8))
VOP(cmp_sd_24, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 24, 8))
VOP(comi_sd_24, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 24, 4))
VOP(cmp_sd_25, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 25, 4))
VOP(comi_sd_25, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 25, 4))
VOP(cmp_sd_26, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 26, 8))
VOP(comi_sd_26, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 26, 8))
VOP(cmp_sd_27, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 27, 4))
VOP(comi_sd_27, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 27, 8))
VOP(cmp_sd_28, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 28, 8))
VOP(comi_sd_28, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 28, 4))
VOP(cmp_sd_29, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 29, 4))
VOP(comi_sd_29, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 29, 4))
VOP(cmp_sd_30, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 30, 8))
VOP(comi_sd_30, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 30, 8))
VOP(cmp_sd_31, __mmask8, _mm_mask_cmp_round_sd_mask(m, IN(__m128d, &a->xd), IN(__m128d, &b->xd), 31, 4))
VOP(comi_sd_31, int, _mm_comi_round_sd(IN(__m128d, &a->xd), IN(__m128d, &b->xd), 31, 8))
static const struct opent ops[] = {
    {"add_ps512_cur", add_ps512_cur, 0},
    {"add_ss_cur", add_ss_cur, 0},
    {"add_ss_z_cur", add_ss_z_cur, 0},
    {"add_ps512_rn", add_ps512_rn, 0},
    {"add_ss_rn", add_ss_rn, 0},
    {"add_ps512_rd", add_ps512_rd, 0},
    {"add_ss_rd", add_ss_rd, 0},
    {"add_ps512_ru", add_ps512_ru, 0},
    {"add_ss_ru", add_ss_ru, 0},
    {"add_ss_z_ru", add_ss_z_ru, 0},
    {"add_ps512_rz", add_ps512_rz, 0},
    {"add_ss_rz", add_ss_rz, 0},
    {"sub_ps512_cur", sub_ps512_cur, 0},
    {"sub_ss_cur", sub_ss_cur, 0},
    {"sub_ss_z_cur", sub_ss_z_cur, 0},
    {"sub_ps512_rn", sub_ps512_rn, 0},
    {"sub_ss_rn", sub_ss_rn, 0},
    {"sub_ps512_rd", sub_ps512_rd, 0},
    {"sub_ss_rd", sub_ss_rd, 0},
    {"sub_ps512_ru", sub_ps512_ru, 0},
    {"sub_ss_ru", sub_ss_ru, 0},
    {"sub_ss_z_ru", sub_ss_z_ru, 0},
    {"sub_ps512_rz", sub_ps512_rz, 0},
    {"sub_ss_rz", sub_ss_rz, 0},
    {"mul_ps512_cur", mul_ps512_cur, 0},
    {"mul_ss_cur", mul_ss_cur, 0},
    {"mul_ss_z_cur", mul_ss_z_cur, 0},
    {"mul_ps512_rn", mul_ps512_rn, 0},
    {"mul_ss_rn", mul_ss_rn, 0},
    {"mul_ps512_rd", mul_ps512_rd, 0},
    {"mul_ss_rd", mul_ss_rd, 0},
    {"mul_ps512_ru", mul_ps512_ru, 0},
    {"mul_ss_ru", mul_ss_ru, 0},
    {"mul_ss_z_ru", mul_ss_z_ru, 0},
    {"mul_ps512_rz", mul_ps512_rz, 0},
    {"mul_ss_rz", mul_ss_rz, 0},
    {"div_ps512_cur", div_ps512_cur, 0},
    {"div_ss_cur", div_ss_cur, 0},
    {"div_ss_z_cur", div_ss_z_cur, 0},
    {"div_ps512_rn", div_ps512_rn, 0},
    {"div_ss_rn", div_ss_rn, 0},
    {"div_ps512_rd", div_ps512_rd, 0},
    {"div_ss_rd", div_ss_rd, 0},
    {"div_ps512_ru", div_ps512_ru, 0},
    {"div_ss_ru", div_ss_ru, 0},
    {"div_ss_z_ru", div_ss_z_ru, 0},
    {"div_ps512_rz", div_ps512_rz, 0},
    {"div_ss_rz", div_ss_rz, 0},
    {"sqrt_ps512_cur", sqrt_ps512_cur, 0},
    {"sqrt_ps512_rn", sqrt_ps512_rn, 0},
    {"sqrt_ss_rn", sqrt_ss_rn, 0},
    {"sqrt_ps512_rd", sqrt_ps512_rd, 0},
    {"sqrt_ss_rd", sqrt_ss_rd, 0},
    {"sqrt_ps512_ru", sqrt_ps512_ru, 0},
    {"sqrt_ss_ru", sqrt_ss_ru, 0},
    {"sqrt_ss_z_ru", sqrt_ss_z_ru, 0},
    {"sqrt_ps512_rz", sqrt_ps512_rz, 0},
    {"sqrt_ss_rz", sqrt_ss_rz, 0},
    {"max_ps512_cur", max_ps512_cur, 0},
    {"max_ss_cur", max_ss_cur, 0},
    {"max_ss_z_cur", max_ss_z_cur, 0},
    {"max_ps512_sae", max_ps512_sae, 0},
    {"max_ss_sae", max_ss_sae, 0},
    {"min_ps512_cur", min_ps512_cur, 0},
    {"min_ss_cur", min_ss_cur, 0},
    {"min_ss_z_cur", min_ss_z_cur, 0},
    {"min_ps512_sae", min_ps512_sae, 0},
    {"min_ss_sae", min_ss_sae, 0},
    {"cmp_ss_0", cmp_ss_0, 0},
    {"comi_ss_0", comi_ss_0, 0},
    {"cmp_ss_1", cmp_ss_1, 0},
    {"comi_ss_1", comi_ss_1, 0},
    {"cmp_ss_2", cmp_ss_2, 0},
    {"comi_ss_2", comi_ss_2, 0},
    {"cmp_ss_3", cmp_ss_3, 0},
    {"comi_ss_3", comi_ss_3, 0},
    {"cmp_ss_4", cmp_ss_4, 0},
    {"comi_ss_4", comi_ss_4, 0},
    {"cmp_ss_5", cmp_ss_5, 0},
    {"comi_ss_5", comi_ss_5, 0},
    {"cmp_ss_6", cmp_ss_6, 0},
    {"comi_ss_6", comi_ss_6, 0},
    {"cmp_ss_7", cmp_ss_7, 0},
    {"comi_ss_7", comi_ss_7, 0},
    {"cmp_ss_8", cmp_ss_8, 0},
    {"comi_ss_8", comi_ss_8, 0},
    {"cmp_ss_9", cmp_ss_9, 0},
    {"comi_ss_9", comi_ss_9, 0},
    {"cmp_ss_10", cmp_ss_10, 0},
    {"comi_ss_10", comi_ss_10, 0},
    {"cmp_ss_11", cmp_ss_11, 0},
    {"comi_ss_11", comi_ss_11, 0},
    {"cmp_ss_12", cmp_ss_12, 0},
    {"comi_ss_12", comi_ss_12, 0},
    {"cmp_ss_13", cmp_ss_13, 0},
    {"comi_ss_13", comi_ss_13, 0},
    {"cmp_ss_14", cmp_ss_14, 0},
    {"comi_ss_14", comi_ss_14, 0},
    {"cmp_ss_15", cmp_ss_15, 0},
    {"comi_ss_15", comi_ss_15, 0},
    {"cmp_ss_16", cmp_ss_16, 0},
    {"comi_ss_16", comi_ss_16, 0},
    {"cmp_ss_17", cmp_ss_17, 0},
    {"comi_ss_17", comi_ss_17, 0},
    {"cmp_ss_18", cmp_ss_18, 0},
    {"comi_ss_18", comi_ss_18, 0},
    {"cmp_ss_19", cmp_ss_19, 0},
    {"comi_ss_19", comi_ss_19, 0},
    {"cmp_ss_20", cmp_ss_20, 0},
    {"comi_ss_20", comi_ss_20, 0},
    {"cmp_ss_21", cmp_ss_21, 0},
    {"comi_ss_21", comi_ss_21, 0},
    {"cmp_ss_22", cmp_ss_22, 0},
    {"comi_ss_22", comi_ss_22, 0},
    {"cmp_ss_23", cmp_ss_23, 0},
    {"comi_ss_23", comi_ss_23, 0},
    {"cmp_ss_24", cmp_ss_24, 0},
    {"comi_ss_24", comi_ss_24, 0},
    {"cmp_ss_25", cmp_ss_25, 0},
    {"comi_ss_25", comi_ss_25, 0},
    {"cmp_ss_26", cmp_ss_26, 0},
    {"comi_ss_26", comi_ss_26, 0},
    {"cmp_ss_27", cmp_ss_27, 0},
    {"comi_ss_27", comi_ss_27, 0},
    {"cmp_ss_28", cmp_ss_28, 0},
    {"comi_ss_28", comi_ss_28, 0},
    {"cmp_ss_29", cmp_ss_29, 0},
    {"comi_ss_29", comi_ss_29, 0},
    {"cmp_ss_30", cmp_ss_30, 0},
    {"comi_ss_30", comi_ss_30, 0},
    {"cmp_ss_31", cmp_ss_31, 0},
    {"comi_ss_31", comi_ss_31, 0},
    {"add_pd512_cur", add_pd512_cur, 1},
    {"add_sd_cur", add_sd_cur, 1},
    {"add_sd_z_cur", add_sd_z_cur, 1},
    {"add_pd512_rn", add_pd512_rn, 1},
    {"add_sd_rn", add_sd_rn, 1},
    {"add_pd512_rd", add_pd512_rd, 1},
    {"add_sd_rd", add_sd_rd, 1},
    {"add_pd512_ru", add_pd512_ru, 1},
    {"add_sd_ru", add_sd_ru, 1},
    {"add_sd_z_ru", add_sd_z_ru, 1},
    {"add_pd512_rz", add_pd512_rz, 1},
    {"add_sd_rz", add_sd_rz, 1},
    {"sub_pd512_cur", sub_pd512_cur, 1},
    {"sub_sd_cur", sub_sd_cur, 1},
    {"sub_sd_z_cur", sub_sd_z_cur, 1},
    {"sub_pd512_rn", sub_pd512_rn, 1},
    {"sub_sd_rn", sub_sd_rn, 1},
    {"sub_pd512_rd", sub_pd512_rd, 1},
    {"sub_sd_rd", sub_sd_rd, 1},
    {"sub_pd512_ru", sub_pd512_ru, 1},
    {"sub_sd_ru", sub_sd_ru, 1},
    {"sub_sd_z_ru", sub_sd_z_ru, 1},
    {"sub_pd512_rz", sub_pd512_rz, 1},
    {"sub_sd_rz", sub_sd_rz, 1},
    {"mul_pd512_cur", mul_pd512_cur, 1},
    {"mul_sd_cur", mul_sd_cur, 1},
    {"mul_sd_z_cur", mul_sd_z_cur, 1},
    {"mul_pd512_rn", mul_pd512_rn, 1},
    {"mul_sd_rn", mul_sd_rn, 1},
    {"mul_pd512_rd", mul_pd512_rd, 1},
    {"mul_sd_rd", mul_sd_rd, 1},
    {"mul_pd512_ru", mul_pd512_ru, 1},
    {"mul_sd_ru", mul_sd_ru, 1},
    {"mul_sd_z_ru", mul_sd_z_ru, 1},
    {"mul_pd512_rz", mul_pd512_rz, 1},
    {"mul_sd_rz", mul_sd_rz, 1},
    {"div_pd512_cur", div_pd512_cur, 1},
    {"div_sd_cur", div_sd_cur, 1},
    {"div_sd_z_cur", div_sd_z_cur, 1},
    {"div_pd512_rn", div_pd512_rn, 1},
    {"div_sd_rn", div_sd_rn, 1},
    {"div_pd512_rd", div_pd512_rd, 1},
    {"div_sd_rd", div_sd_rd, 1},
    {"div_pd512_ru", div_pd512_ru, 1},
    {"div_sd_ru", div_sd_ru, 1},
    {"div_sd_z_ru", div_sd_z_ru, 1},
    {"div_pd512_rz", div_pd512_rz, 1},
    {"div_sd_rz", div_sd_rz, 1},
    {"sqrt_pd512_cur", sqrt_pd512_cur, 1},
    {"sqrt_pd512_rn", sqrt_pd512_rn, 1},
    {"sqrt_sd_rn", sqrt_sd_rn, 1},
    {"sqrt_pd512_rd", sqrt_pd512_rd, 1},
    {"sqrt_sd_rd", sqrt_sd_rd, 1},
    {"sqrt_pd512_ru", sqrt_pd512_ru, 1},
    {"sqrt_sd_ru", sqrt_sd_ru, 1},
    {"sqrt_sd_z_ru", sqrt_sd_z_ru, 1},
    {"sqrt_pd512_rz", sqrt_pd512_rz, 1},
    {"sqrt_sd_rz", sqrt_sd_rz, 1},
    {"max_pd512_cur", max_pd512_cur, 1},
    {"max_sd_cur", max_sd_cur, 1},
    {"max_sd_z_cur", max_sd_z_cur, 1},
    {"max_pd512_sae", max_pd512_sae, 1},
    {"max_sd_sae", max_sd_sae, 1},
    {"min_pd512_cur", min_pd512_cur, 1},
    {"min_sd_cur", min_sd_cur, 1},
    {"min_sd_z_cur", min_sd_z_cur, 1},
    {"min_pd512_sae", min_pd512_sae, 1},
    {"min_sd_sae", min_sd_sae, 1},
    {"cmp_sd_0", cmp_sd_0, 1},
    {"comi_sd_0", comi_sd_0, 1},
    {"cmp_sd_1", cmp_sd_1, 1},
    {"comi_sd_1", comi_sd_1, 1},
    {"cmp_sd_2", cmp_sd_2, 1},
    {"comi_sd_2", comi_sd_2, 1},
    {"cmp_sd_3", cmp_sd_3, 1},
    {"comi_sd_3", comi_sd_3, 1},
    {"cmp_sd_4", cmp_sd_4, 1},
    {"comi_sd_4", comi_sd_4, 1},
    {"cmp_sd_5", cmp_sd_5, 1},
    {"comi_sd_5", comi_sd_5, 1},
    {"cmp_sd_6", cmp_sd_6, 1},
    {"comi_sd_6", comi_sd_6, 1},
    {"cmp_sd_7", cmp_sd_7, 1},
    {"comi_sd_7", comi_sd_7, 1},
    {"cmp_sd_8", cmp_sd_8, 1},
    {"comi_sd_8", comi_sd_8, 1},
    {"cmp_sd_9", cmp_sd_9, 1},
    {"comi_sd_9", comi_sd_9, 1},
    {"cmp_sd_10", cmp_sd_10, 1},
    {"comi_sd_10", comi_sd_10, 1},
    {"cmp_sd_11", cmp_sd_11, 1},
    {"comi_sd_11", comi_sd_11, 1},
    {"cmp_sd_12", cmp_sd_12, 1},
    {"comi_sd_12", comi_sd_12, 1},
    {"cmp_sd_13", cmp_sd_13, 1},
    {"comi_sd_13", comi_sd_13, 1},
    {"cmp_sd_14", cmp_sd_14, 1},
    {"comi_sd_14", comi_sd_14, 1},
    {"cmp_sd_15", cmp_sd_15, 1},
    {"comi_sd_15", comi_sd_15, 1},
    {"cmp_sd_16", cmp_sd_16, 1},
    {"comi_sd_16", comi_sd_16, 1},
    {"cmp_sd_17", cmp_sd_17, 1},
    {"comi_sd_17", comi_sd_17, 1},
    {"cmp_sd_18", cmp_sd_18, 1},
    {"comi_sd_18", comi_sd_18, 1},
    {"cmp_sd_19", cmp_sd_19, 1},
    {"comi_sd_19", comi_sd_19, 1},
    {"cmp_sd_20", cmp_sd_20, 1},
    {"comi_sd_20", comi_sd_20, 1},
    {"cmp_sd_21", cmp_sd_21, 1},
    {"comi_sd_21", comi_sd_21, 1},
    {"cmp_sd_22", cmp_sd_22, 1},
    {"comi_sd_22", comi_sd_22, 1},
    {"cmp_sd_23", cmp_sd_23, 1},
    {"comi_sd_23", comi_sd_23, 1},
    {"cmp_sd_24", cmp_sd_24, 1},
    {"comi_sd_24", comi_sd_24, 1},
    {"cmp_sd_25", cmp_sd_25, 1},
    {"comi_sd_25", comi_sd_25, 1},
    {"cmp_sd_26", cmp_sd_26, 1},
    {"comi_sd_26", comi_sd_26, 1},
    {"cmp_sd_27", cmp_sd_27, 1},
    {"comi_sd_27", comi_sd_27, 1},
    {"cmp_sd_28", cmp_sd_28, 1},
    {"comi_sd_28", comi_sd_28, 1},
    {"cmp_sd_29", cmp_sd_29, 1},
    {"comi_sd_29", comi_sd_29, 1},
    {"cmp_sd_30", cmp_sd_30, 1},
    {"comi_sd_30", comi_sd_30, 1},
    {"cmp_sd_31", cmp_sd_31, 1},
    {"comi_sd_31", comi_sd_31, 1}};
int main(void) {
  run_ops(ops, COUNTOF(ops), 120, prep_pair);
  return 0;
}
