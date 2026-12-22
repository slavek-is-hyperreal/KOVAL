// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Conversions between float, double and 32 and 64-bit integers.
#include "float512_common.h"
static void prep_cvt(V *a, V *b, V *c, int dbl, int it) {
  if (it % 3 == 0) filli(a->q, 8); else fillv(a, dbl);
  fillv(b, dbl);
  fillv(c, dbl);
}
VOP(cvtps_epi32_128, __m128i, _mm_mask_cvtps_epi32(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvtps_epi32_128_z, __m128i, _mm_maskz_cvtps_epi32(m, IN(__m128, &a->xs)))
VOP(cvtps_epi32_256, __m256i, _mm256_mask_cvtps_epi32(IN(__m256i, &b->yi), m, IN(__m256, &a->ys)))
VOP(cvtps_epi32_256_z, __m256i, _mm256_maskz_cvtps_epi32(m, IN(__m256, &a->ys)))
VOP(cvtps_epi32_512, __m512i, _mm512_mask_cvtps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs)))
VOP(cvtps_epi32_512_z, __m512i, _mm512_maskz_cvtps_epi32(m, IN(__m512, &a->zs)))
VOP(cvtps_epi32_512_cur, __m512i, _mm512_mask_cvt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 4))
VOP(cvtps_epi32_512_rn, __m512i, _mm512_mask_cvt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 8))
VOP(cvtps_epi32_512_rd, __m512i, _mm512_mask_cvt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 9))
VOP(cvtps_epi32_512_ru, __m512i, _mm512_mask_cvt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 10))
VOP(cvtps_epi32_512_rz, __m512i, _mm512_mask_cvt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 11))
VOP(cvtps_epu32_128, __m128i, _mm_mask_cvtps_epu32(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvtps_epu32_128_z, __m128i, _mm_maskz_cvtps_epu32(m, IN(__m128, &a->xs)))
VOP(cvtps_epu32_256, __m256i, _mm256_mask_cvtps_epu32(IN(__m256i, &b->yi), m, IN(__m256, &a->ys)))
VOP(cvtps_epu32_256_z, __m256i, _mm256_maskz_cvtps_epu32(m, IN(__m256, &a->ys)))
VOP(cvtps_epu32_512, __m512i, _mm512_mask_cvtps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs)))
VOP(cvtps_epu32_512_z, __m512i, _mm512_maskz_cvtps_epu32(m, IN(__m512, &a->zs)))
VOP(cvtps_epu32_512_cur, __m512i, _mm512_mask_cvt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 4))
VOP(cvtps_epu32_512_rn, __m512i, _mm512_mask_cvt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 8))
VOP(cvtps_epu32_512_rd, __m512i, _mm512_mask_cvt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 9))
VOP(cvtps_epu32_512_ru, __m512i, _mm512_mask_cvt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 10))
VOP(cvtps_epu32_512_rz, __m512i, _mm512_mask_cvt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 11))
VOP(cvtps_epi64_128, __m128i, _mm_mask_cvtps_epi64(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvtps_epi64_128_z, __m128i, _mm_maskz_cvtps_epi64(m, IN(__m128, &a->xs)))
VOP(cvtps_epi64_256, __m256i, _mm256_mask_cvtps_epi64(IN(__m256i, &b->yi), m, IN(__m128, &a->xs)))
VOP(cvtps_epi64_256_z, __m256i, _mm256_maskz_cvtps_epi64(m, IN(__m128, &a->xs)))
VOP(cvtps_epi64_512, __m512i, _mm512_mask_cvtps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys)))
VOP(cvtps_epi64_512_z, __m512i, _mm512_maskz_cvtps_epi64(m, IN(__m256, &a->ys)))
VOP(cvtps_epi64_512_cur, __m512i, _mm512_mask_cvt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 4))
VOP(cvtps_epi64_512_rn, __m512i, _mm512_mask_cvt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 8))
VOP(cvtps_epi64_512_rd, __m512i, _mm512_mask_cvt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 9))
VOP(cvtps_epi64_512_ru, __m512i, _mm512_mask_cvt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 10))
VOP(cvtps_epi64_512_rz, __m512i, _mm512_mask_cvt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 11))
VOP(cvtps_epu64_128, __m128i, _mm_mask_cvtps_epu64(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvtps_epu64_128_z, __m128i, _mm_maskz_cvtps_epu64(m, IN(__m128, &a->xs)))
VOP(cvtps_epu64_256, __m256i, _mm256_mask_cvtps_epu64(IN(__m256i, &b->yi), m, IN(__m128, &a->xs)))
VOP(cvtps_epu64_256_z, __m256i, _mm256_maskz_cvtps_epu64(m, IN(__m128, &a->xs)))
VOP(cvtps_epu64_512, __m512i, _mm512_mask_cvtps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys)))
VOP(cvtps_epu64_512_z, __m512i, _mm512_maskz_cvtps_epu64(m, IN(__m256, &a->ys)))
VOP(cvtps_epu64_512_cur, __m512i, _mm512_mask_cvt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 4))
VOP(cvtps_epu64_512_rn, __m512i, _mm512_mask_cvt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 8))
VOP(cvtps_epu64_512_rd, __m512i, _mm512_mask_cvt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 9))
VOP(cvtps_epu64_512_ru, __m512i, _mm512_mask_cvt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 10))
VOP(cvtps_epu64_512_rz, __m512i, _mm512_mask_cvt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 11))
VOP(cvtpd_epi32_128, __m128i, _mm_mask_cvtpd_epi32(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvtpd_epi32_128_z, __m128i, _mm_maskz_cvtpd_epi32(m, IN(__m128d, &a->xd)))
VOP(cvtpd_epi32_512, __m256i, _mm512_mask_cvtpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd)))
VOP(cvtpd_epi32_512_z, __m256i, _mm512_maskz_cvtpd_epi32(m, IN(__m512d, &a->zd)))
VOP(cvtpd_epi32_512_cur, __m256i, _mm512_mask_cvt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 4))
VOP(cvtpd_epi32_512_rn, __m256i, _mm512_mask_cvt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_epi32_512_rd, __m256i, _mm512_mask_cvt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 9))
VOP(cvtpd_epi32_512_ru, __m256i, _mm512_mask_cvt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 10))
VOP(cvtpd_epi32_512_rz, __m256i, _mm512_mask_cvt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 11))
VOP(cvtpd_epu32_128, __m128i, _mm_mask_cvtpd_epu32(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvtpd_epu32_128_z, __m128i, _mm_maskz_cvtpd_epu32(m, IN(__m128d, &a->xd)))
VOP(cvtpd_epu32_256, __m128i, _mm256_mask_cvtpd_epu32(IN(__m128i, &b->xi), m, IN(__m256d, &a->yd)))
VOP(cvtpd_epu32_256_z, __m128i, _mm256_maskz_cvtpd_epu32(m, IN(__m256d, &a->yd)))
VOP(cvtpd_epu32_512, __m256i, _mm512_mask_cvtpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd)))
VOP(cvtpd_epu32_512_z, __m256i, _mm512_maskz_cvtpd_epu32(m, IN(__m512d, &a->zd)))
VOP(cvtpd_epu32_512_cur, __m256i, _mm512_mask_cvt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 4))
VOP(cvtpd_epu32_512_rn, __m256i, _mm512_mask_cvt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_epu32_512_rd, __m256i, _mm512_mask_cvt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 9))
VOP(cvtpd_epu32_512_ru, __m256i, _mm512_mask_cvt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 10))
VOP(cvtpd_epu32_512_rz, __m256i, _mm512_mask_cvt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 11))
VOP(cvtpd_epi64_128, __m128i, _mm_mask_cvtpd_epi64(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvtpd_epi64_128_z, __m128i, _mm_maskz_cvtpd_epi64(m, IN(__m128d, &a->xd)))
VOP(cvtpd_epi64_256, __m256i, _mm256_mask_cvtpd_epi64(IN(__m256i, &b->yi), m, IN(__m256d, &a->yd)))
VOP(cvtpd_epi64_256_z, __m256i, _mm256_maskz_cvtpd_epi64(m, IN(__m256d, &a->yd)))
VOP(cvtpd_epi64_512, __m512i, _mm512_mask_cvtpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd)))
VOP(cvtpd_epi64_512_z, __m512i, _mm512_maskz_cvtpd_epi64(m, IN(__m512d, &a->zd)))
VOP(cvtpd_epi64_512_cur, __m512i, _mm512_mask_cvt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 4))
VOP(cvtpd_epi64_512_rn, __m512i, _mm512_mask_cvt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_epi64_512_rd, __m512i, _mm512_mask_cvt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 9))
VOP(cvtpd_epi64_512_ru, __m512i, _mm512_mask_cvt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 10))
VOP(cvtpd_epi64_512_rz, __m512i, _mm512_mask_cvt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 11))
VOP(cvtpd_epu64_128, __m128i, _mm_mask_cvtpd_epu64(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvtpd_epu64_128_z, __m128i, _mm_maskz_cvtpd_epu64(m, IN(__m128d, &a->xd)))
VOP(cvtpd_epu64_256, __m256i, _mm256_mask_cvtpd_epu64(IN(__m256i, &b->yi), m, IN(__m256d, &a->yd)))
VOP(cvtpd_epu64_256_z, __m256i, _mm256_maskz_cvtpd_epu64(m, IN(__m256d, &a->yd)))
VOP(cvtpd_epu64_512, __m512i, _mm512_mask_cvtpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd)))
VOP(cvtpd_epu64_512_z, __m512i, _mm512_maskz_cvtpd_epu64(m, IN(__m512d, &a->zd)))
VOP(cvtpd_epu64_512_cur, __m512i, _mm512_mask_cvt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 4))
VOP(cvtpd_epu64_512_rn, __m512i, _mm512_mask_cvt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_epu64_512_rd, __m512i, _mm512_mask_cvt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 9))
VOP(cvtpd_epu64_512_ru, __m512i, _mm512_mask_cvt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 10))
VOP(cvtpd_epu64_512_rz, __m512i, _mm512_mask_cvt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 11))
VOP(cvttps_epi32_128, __m128i, _mm_mask_cvttps_epi32(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvttps_epi32_128_z, __m128i, _mm_maskz_cvttps_epi32(m, IN(__m128, &a->xs)))
VOP(cvttps_epi32_512, __m512i, _mm512_mask_cvttps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs)))
VOP(cvttps_epi32_512_z, __m512i, _mm512_maskz_cvttps_epi32(m, IN(__m512, &a->zs)))
VOP(cvttps_epi32_512_cur, __m512i, _mm512_mask_cvtt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 4))
VOP(cvttps_epi32_512_sae, __m512i, _mm512_mask_cvtt_roundps_epi32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 8))
VOP(cvttps_epu32_128, __m128i, _mm_mask_cvttps_epu32(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvttps_epu32_128_z, __m128i, _mm_maskz_cvttps_epu32(m, IN(__m128, &a->xs)))
VOP(cvttps_epu32_256, __m256i, _mm256_mask_cvttps_epu32(IN(__m256i, &b->yi), m, IN(__m256, &a->ys)))
VOP(cvttps_epu32_256_z, __m256i, _mm256_maskz_cvttps_epu32(m, IN(__m256, &a->ys)))
VOP(cvttps_epu32_512, __m512i, _mm512_mask_cvttps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs)))
VOP(cvttps_epu32_512_z, __m512i, _mm512_maskz_cvttps_epu32(m, IN(__m512, &a->zs)))
VOP(cvttps_epu32_512_cur, __m512i, _mm512_mask_cvtt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 4))
VOP(cvttps_epu32_512_sae, __m512i, _mm512_mask_cvtt_roundps_epu32(IN(__m512i, &b->zi), m, IN(__m512, &a->zs), 8))
VOP(cvttps_epi64_128, __m128i, _mm_mask_cvttps_epi64(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvttps_epi64_128_z, __m128i, _mm_maskz_cvttps_epi64(m, IN(__m128, &a->xs)))
VOP(cvttps_epi64_256, __m256i, _mm256_mask_cvttps_epi64(IN(__m256i, &b->yi), m, IN(__m128, &a->xs)))
VOP(cvttps_epi64_256_z, __m256i, _mm256_maskz_cvttps_epi64(m, IN(__m128, &a->xs)))
VOP(cvttps_epi64_512, __m512i, _mm512_mask_cvttps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys)))
VOP(cvttps_epi64_512_z, __m512i, _mm512_maskz_cvttps_epi64(m, IN(__m256, &a->ys)))
VOP(cvttps_epi64_512_cur, __m512i, _mm512_mask_cvtt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 4))
VOP(cvttps_epi64_512_sae, __m512i, _mm512_mask_cvtt_roundps_epi64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 8))
VOP(cvttps_epu64_128, __m128i, _mm_mask_cvttps_epu64(IN(__m128i, &b->xi), m, IN(__m128, &a->xs)))
VOP(cvttps_epu64_128_z, __m128i, _mm_maskz_cvttps_epu64(m, IN(__m128, &a->xs)))
VOP(cvttps_epu64_256, __m256i, _mm256_mask_cvttps_epu64(IN(__m256i, &b->yi), m, IN(__m128, &a->xs)))
VOP(cvttps_epu64_256_z, __m256i, _mm256_maskz_cvttps_epu64(m, IN(__m128, &a->xs)))
VOP(cvttps_epu64_512, __m512i, _mm512_mask_cvttps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys)))
VOP(cvttps_epu64_512_z, __m512i, _mm512_maskz_cvttps_epu64(m, IN(__m256, &a->ys)))
VOP(cvttps_epu64_512_cur, __m512i, _mm512_mask_cvtt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 4))
VOP(cvttps_epu64_512_sae, __m512i, _mm512_mask_cvtt_roundps_epu64(IN(__m512i, &b->zi), m, IN(__m256, &a->ys), 8))
VOP(cvttpd_epi32_128, __m128i, _mm_mask_cvttpd_epi32(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvttpd_epi32_128_z, __m128i, _mm_maskz_cvttpd_epi32(m, IN(__m128d, &a->xd)))
VOP(cvttpd_epi32_512, __m256i, _mm512_mask_cvttpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd)))
VOP(cvttpd_epi32_512_z, __m256i, _mm512_maskz_cvttpd_epi32(m, IN(__m512d, &a->zd)))
VOP(cvttpd_epi32_512_cur, __m256i, _mm512_mask_cvtt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 4))
VOP(cvttpd_epi32_512_sae, __m256i, _mm512_mask_cvtt_roundpd_epi32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 8))
VOP(cvttpd_epu32_128, __m128i, _mm_mask_cvttpd_epu32(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvttpd_epu32_128_z, __m128i, _mm_maskz_cvttpd_epu32(m, IN(__m128d, &a->xd)))
VOP(cvttpd_epu32_256, __m128i, _mm256_mask_cvttpd_epu32(IN(__m128i, &b->xi), m, IN(__m256d, &a->yd)))
VOP(cvttpd_epu32_256_z, __m128i, _mm256_maskz_cvttpd_epu32(m, IN(__m256d, &a->yd)))
VOP(cvttpd_epu32_512, __m256i, _mm512_mask_cvttpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd)))
VOP(cvttpd_epu32_512_z, __m256i, _mm512_maskz_cvttpd_epu32(m, IN(__m512d, &a->zd)))
VOP(cvttpd_epu32_512_cur, __m256i, _mm512_mask_cvtt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 4))
VOP(cvttpd_epu32_512_sae, __m256i, _mm512_mask_cvtt_roundpd_epu32(IN(__m256i, &b->yi), m, IN(__m512d, &a->zd), 8))
VOP(cvttpd_epi64_128, __m128i, _mm_mask_cvttpd_epi64(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvttpd_epi64_128_z, __m128i, _mm_maskz_cvttpd_epi64(m, IN(__m128d, &a->xd)))
VOP(cvttpd_epi64_256, __m256i, _mm256_mask_cvttpd_epi64(IN(__m256i, &b->yi), m, IN(__m256d, &a->yd)))
VOP(cvttpd_epi64_256_z, __m256i, _mm256_maskz_cvttpd_epi64(m, IN(__m256d, &a->yd)))
VOP(cvttpd_epi64_512, __m512i, _mm512_mask_cvttpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd)))
VOP(cvttpd_epi64_512_z, __m512i, _mm512_maskz_cvttpd_epi64(m, IN(__m512d, &a->zd)))
VOP(cvttpd_epi64_512_cur, __m512i, _mm512_mask_cvtt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 4))
VOP(cvttpd_epi64_512_sae, __m512i, _mm512_mask_cvtt_roundpd_epi64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 8))
VOP(cvttpd_epu64_128, __m128i, _mm_mask_cvttpd_epu64(IN(__m128i, &b->xi), m, IN(__m128d, &a->xd)))
VOP(cvttpd_epu64_128_z, __m128i, _mm_maskz_cvttpd_epu64(m, IN(__m128d, &a->xd)))
VOP(cvttpd_epu64_256, __m256i, _mm256_mask_cvttpd_epu64(IN(__m256i, &b->yi), m, IN(__m256d, &a->yd)))
VOP(cvttpd_epu64_256_z, __m256i, _mm256_maskz_cvttpd_epu64(m, IN(__m256d, &a->yd)))
VOP(cvttpd_epu64_512, __m512i, _mm512_mask_cvttpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd)))
VOP(cvttpd_epu64_512_z, __m512i, _mm512_maskz_cvttpd_epu64(m, IN(__m512d, &a->zd)))
VOP(cvttpd_epu64_512_cur, __m512i, _mm512_mask_cvtt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 4))
VOP(cvttpd_epu64_512_sae, __m512i, _mm512_mask_cvtt_roundpd_epu64(IN(__m512i, &b->zi), m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_ps_128, __m128, _mm_mask_cvtpd_ps(IN(__m128, &b->xs), m, IN(__m128d, &a->xd)))
VOP(cvtpd_ps_512, __m256, _mm512_mask_cvtpd_ps(IN(__m256, &b->ys), m, IN(__m512d, &a->zd)))
VOP(cvtpd_ps_512_cur, __m256, _mm512_maskz_cvt_roundpd_ps(m, IN(__m512d, &a->zd), 4))
VOP(cvtpd_ps_512_rn, __m256, _mm512_maskz_cvt_roundpd_ps(m, IN(__m512d, &a->zd), 8))
VOP(cvtpd_ps_512_rd, __m256, _mm512_maskz_cvt_roundpd_ps(m, IN(__m512d, &a->zd), 9))
VOP(cvtpd_ps_512_ru, __m256, _mm512_maskz_cvt_roundpd_ps(m, IN(__m512d, &a->zd), 10))
VOP(cvtpd_ps_512_rz, __m256, _mm512_maskz_cvt_roundpd_ps(m, IN(__m512d, &a->zd), 11))
VOP(cvtps_pd_512_cur, __m512d, _mm512_mask_cvt_roundps_pd(IN(__m512d, &b->zd), m, IN(__m256, &a->ys), 4))
VOP(cvtps_pd_512_sae, __m512d, _mm512_mask_cvt_roundps_pd(IN(__m512d, &b->zd), m, IN(__m256, &a->ys), 8))
VOP(cvtsd_ss_cur, __m128, _mm_mask_cvt_roundsd_ss(IN(__m128, &c->xs), m, IN(__m128, &b->xs), IN(__m128d, &a->xd), 4))
VOP(cvtsd_ss_rn, __m128, _mm_mask_cvt_roundsd_ss(IN(__m128, &c->xs), m, IN(__m128, &b->xs), IN(__m128d, &a->xd), 8))
VOP(cvtsd_ss_rd, __m128, _mm_mask_cvt_roundsd_ss(IN(__m128, &c->xs), m, IN(__m128, &b->xs), IN(__m128d, &a->xd), 9))
VOP(cvtsd_ss_ru, __m128, _mm_mask_cvt_roundsd_ss(IN(__m128, &c->xs), m, IN(__m128, &b->xs), IN(__m128d, &a->xd), 10))
VOP(cvtsd_ss_rz, __m128, _mm_mask_cvt_roundsd_ss(IN(__m128, &c->xs), m, IN(__m128, &b->xs), IN(__m128d, &a->xd), 11))
VOP(cvtss_sd_cur, __m128d, _mm_mask_cvt_roundss_sd(IN(__m128d, &c->xd), m, IN(__m128d, &b->xd), IN(__m128, &a->xs), 4))
VOP(cvtss_sd_sae, __m128d, _mm_mask_cvt_roundss_sd(IN(__m128d, &c->xd), m, IN(__m128d, &b->xd), IN(__m128, &a->xs), 8))
VOP(cvtss_i32_cur, int, _mm_cvt_roundss_i32(IN(__m128, &a->xs), 4))
VOP(cvtss_i32_rn, int, _mm_cvt_roundss_i32(IN(__m128, &a->xs), 8))
VOP(cvtss_i32_rd, int, _mm_cvt_roundss_i32(IN(__m128, &a->xs), 9))
VOP(cvtss_i32_ru, int, _mm_cvt_roundss_i32(IN(__m128, &a->xs), 10))
VOP(cvtss_i32_rz, int, _mm_cvt_roundss_i32(IN(__m128, &a->xs), 11))
VOP(cvttss_i32_cur, int, _mm_cvtt_roundss_i32(IN(__m128, &a->xs), 4))
VOP(cvttss_i32_sae, int, _mm_cvtt_roundss_i32(IN(__m128, &a->xs), 8))
VOP(cvtss_u32_cur, unsigned, _mm_cvt_roundss_u32(IN(__m128, &a->xs), 4))
VOP(cvtss_u32_rn, unsigned, _mm_cvt_roundss_u32(IN(__m128, &a->xs), 8))
VOP(cvtss_u32_rd, unsigned, _mm_cvt_roundss_u32(IN(__m128, &a->xs), 9))
VOP(cvtss_u32_ru, unsigned, _mm_cvt_roundss_u32(IN(__m128, &a->xs), 10))
VOP(cvtss_u32_rz, unsigned, _mm_cvt_roundss_u32(IN(__m128, &a->xs), 11))
VOP(cvttss_u32_cur, unsigned, _mm_cvtt_roundss_u32(IN(__m128, &a->xs), 4))
VOP(cvttss_u32_sae, unsigned, _mm_cvtt_roundss_u32(IN(__m128, &a->xs), 8))
VOP(cvtsd_i32_cur, int, _mm_cvt_roundsd_i32(IN(__m128d, &a->xd), 4))
VOP(cvtsd_i32_rn, int, _mm_cvt_roundsd_i32(IN(__m128d, &a->xd), 8))
VOP(cvtsd_i32_rd, int, _mm_cvt_roundsd_i32(IN(__m128d, &a->xd), 9))
VOP(cvtsd_i32_ru, int, _mm_cvt_roundsd_i32(IN(__m128d, &a->xd), 10))
VOP(cvtsd_i32_rz, int, _mm_cvt_roundsd_i32(IN(__m128d, &a->xd), 11))
VOP(cvttsd_i32_cur, int, _mm_cvtt_roundsd_i32(IN(__m128d, &a->xd), 4))
VOP(cvttsd_i32_sae, int, _mm_cvtt_roundsd_i32(IN(__m128d, &a->xd), 8))
VOP(cvtsd_u32_cur, unsigned, _mm_cvt_roundsd_u32(IN(__m128d, &a->xd), 4))
VOP(cvtsd_u32_rn, unsigned, _mm_cvt_roundsd_u32(IN(__m128d, &a->xd), 8))
VOP(cvtsd_u32_rd, unsigned, _mm_cvt_roundsd_u32(IN(__m128d, &a->xd), 9))
VOP(cvtsd_u32_ru, unsigned, _mm_cvt_roundsd_u32(IN(__m128d, &a->xd), 10))
VOP(cvtsd_u32_rz, unsigned, _mm_cvt_roundsd_u32(IN(__m128d, &a->xd), 11))
VOP(cvttsd_u32_cur, unsigned, _mm_cvtt_roundsd_u32(IN(__m128d, &a->xd), 4))
VOP(cvttsd_u32_sae, unsigned, _mm_cvtt_roundsd_u32(IN(__m128d, &a->xd), 8))
VOP(cvti32_ss_cur, __m128, _mm_cvt_roundi32_ss(IN(__m128, &b->xs), IN(__typeof__((int)a->d[0]), &a->d[0]) , 4))
VOP(cvti32_ss_rn, __m128, _mm_cvt_roundi32_ss(IN(__m128, &b->xs), IN(__typeof__((int)a->d[0]), &a->d[0]) , 8))
VOP(cvti32_ss_rd, __m128, _mm_cvt_roundi32_ss(IN(__m128, &b->xs), IN(__typeof__((int)a->d[0]), &a->d[0]) , 9))
VOP(cvti32_ss_ru, __m128, _mm_cvt_roundi32_ss(IN(__m128, &b->xs), IN(__typeof__((int)a->d[0]), &a->d[0]) , 10))
VOP(cvti32_ss_rz, __m128, _mm_cvt_roundi32_ss(IN(__m128, &b->xs), IN(__typeof__((int)a->d[0]), &a->d[0]) , 11))
VOP(cvtu32_ss_cur, __m128, _mm_cvt_roundu32_ss(IN(__m128, &b->xs), IN(__typeof__(a->d[0]), &a->d[0]) , 4))
VOP(cvtu32_ss_rn, __m128, _mm_cvt_roundu32_ss(IN(__m128, &b->xs), IN(__typeof__(a->d[0]), &a->d[0]) , 8))
VOP(cvtu32_ss_rd, __m128, _mm_cvt_roundu32_ss(IN(__m128, &b->xs), IN(__typeof__(a->d[0]), &a->d[0]) , 9))
VOP(cvtu32_ss_ru, __m128, _mm_cvt_roundu32_ss(IN(__m128, &b->xs), IN(__typeof__(a->d[0]), &a->d[0]) , 10))
VOP(cvtu32_ss_rz, __m128, _mm_cvt_roundu32_ss(IN(__m128, &b->xs), IN(__typeof__(a->d[0]), &a->d[0]) , 11))
VOP(cvtepi32_ps512_cur, __m512, _mm512_mask_cvt_roundepi32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 4))
VOP(cvtepi64_ps512_cur, __m256, _mm512_mask_cvt_roundepi64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 4))
VOP(cvtepi64_pd512_cur, __m512d, _mm512_mask_cvt_roundepi64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 4))
VOP(cvtepu32_ps512_cur, __m512, _mm512_mask_cvt_roundepu32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 4))
VOP(cvtepu64_ps512_cur, __m256, _mm512_mask_cvt_roundepu64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 4))
VOP(cvtepu64_pd512_cur, __m512d, _mm512_mask_cvt_roundepu64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 4))
VOP(cvtepi32_ps512_rn, __m512, _mm512_mask_cvt_roundepi32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 8))
VOP(cvtepi64_ps512_rn, __m256, _mm512_mask_cvt_roundepi64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 8))
VOP(cvtepi64_pd512_rn, __m512d, _mm512_mask_cvt_roundepi64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 8))
VOP(cvtepu32_ps512_rn, __m512, _mm512_mask_cvt_roundepu32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 8))
VOP(cvtepu64_ps512_rn, __m256, _mm512_mask_cvt_roundepu64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 8))
VOP(cvtepu64_pd512_rn, __m512d, _mm512_mask_cvt_roundepu64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 8))
VOP(cvtepi32_ps512_rd, __m512, _mm512_mask_cvt_roundepi32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 9))
VOP(cvtepi64_ps512_rd, __m256, _mm512_mask_cvt_roundepi64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 9))
VOP(cvtepi64_pd512_rd, __m512d, _mm512_mask_cvt_roundepi64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 9))
VOP(cvtepu32_ps512_rd, __m512, _mm512_mask_cvt_roundepu32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 9))
VOP(cvtepu64_ps512_rd, __m256, _mm512_mask_cvt_roundepu64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 9))
VOP(cvtepu64_pd512_rd, __m512d, _mm512_mask_cvt_roundepu64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 9))
VOP(cvtepi32_ps512_ru, __m512, _mm512_mask_cvt_roundepi32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 10))
VOP(cvtepi64_ps512_ru, __m256, _mm512_mask_cvt_roundepi64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 10))
VOP(cvtepi64_pd512_ru, __m512d, _mm512_mask_cvt_roundepi64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 10))
VOP(cvtepu32_ps512_ru, __m512, _mm512_mask_cvt_roundepu32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 10))
VOP(cvtepu64_ps512_ru, __m256, _mm512_mask_cvt_roundepu64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 10))
VOP(cvtepu64_pd512_ru, __m512d, _mm512_mask_cvt_roundepu64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 10))
VOP(cvtepi32_ps512_rz, __m512, _mm512_mask_cvt_roundepi32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 11))
VOP(cvtepi64_ps512_rz, __m256, _mm512_mask_cvt_roundepi64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 11))
VOP(cvtepi64_pd512_rz, __m512d, _mm512_mask_cvt_roundepi64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 11))
VOP(cvtepu32_ps512_rz, __m512, _mm512_mask_cvt_roundepu32_ps(IN(__m512, &b->zs), m, IN(__m512i, &a->zi), 11))
VOP(cvtepu64_ps512_rz, __m256, _mm512_mask_cvt_roundepu64_ps(IN(__m256, &b->ys), m, IN(__m512i, &a->zi), 11))
VOP(cvtepu64_pd512_rz, __m512d, _mm512_mask_cvt_roundepu64_pd(IN(__m512d, &b->zd), m, IN(__m512i, &a->zi), 11))
VOP(cvtepi64_ps128, __m128, _mm_mask_cvtepi64_ps(IN(__m128, &b->xs), m, IN(__m128i, &a->xi)))
VOP(cvtepi64_ps128z, __m128, _mm_maskz_cvtepi64_ps(m, IN(__m128i, &a->xi)))
VOP(cvtepu64_ps128, __m128, _mm_mask_cvtepu64_ps(IN(__m128, &b->xs), m, IN(__m128i, &a->xi)))
VOP(cvtepu64_ps128z, __m128, _mm_maskz_cvtepu64_ps(m, IN(__m128i, &a->xi)))
static const struct opent ops[] = {
    {"cvtps_epi32_128", cvtps_epi32_128, 0},
    {"cvtps_epi32_128_z", cvtps_epi32_128_z, 0},
    {"cvtps_epi32_256", cvtps_epi32_256, 0},
    {"cvtps_epi32_256_z", cvtps_epi32_256_z, 0},
    {"cvtps_epi32_512", cvtps_epi32_512, 0},
    {"cvtps_epi32_512_z", cvtps_epi32_512_z, 0},
    {"cvtps_epi32_512_cur", cvtps_epi32_512_cur, 0},
    {"cvtps_epi32_512_rn", cvtps_epi32_512_rn, 0},
    {"cvtps_epi32_512_rd", cvtps_epi32_512_rd, 0},
    {"cvtps_epi32_512_ru", cvtps_epi32_512_ru, 0},
    {"cvtps_epi32_512_rz", cvtps_epi32_512_rz, 0},
    {"cvtps_epu32_128", cvtps_epu32_128, 0},
    {"cvtps_epu32_128_z", cvtps_epu32_128_z, 0},
    {"cvtps_epu32_256", cvtps_epu32_256, 0},
    {"cvtps_epu32_256_z", cvtps_epu32_256_z, 0},
    {"cvtps_epu32_512", cvtps_epu32_512, 0},
    {"cvtps_epu32_512_z", cvtps_epu32_512_z, 0},
    {"cvtps_epu32_512_cur", cvtps_epu32_512_cur, 0},
    {"cvtps_epu32_512_rn", cvtps_epu32_512_rn, 0},
    {"cvtps_epu32_512_rd", cvtps_epu32_512_rd, 0},
    {"cvtps_epu32_512_ru", cvtps_epu32_512_ru, 0},
    {"cvtps_epu32_512_rz", cvtps_epu32_512_rz, 0},
    {"cvtps_epi64_128", cvtps_epi64_128, 0},
    {"cvtps_epi64_128_z", cvtps_epi64_128_z, 0},
    {"cvtps_epi64_256", cvtps_epi64_256, 0},
    {"cvtps_epi64_256_z", cvtps_epi64_256_z, 0},
    {"cvtps_epi64_512", cvtps_epi64_512, 0},
    {"cvtps_epi64_512_z", cvtps_epi64_512_z, 0},
    {"cvtps_epi64_512_cur", cvtps_epi64_512_cur, 0},
    {"cvtps_epi64_512_rn", cvtps_epi64_512_rn, 0},
    {"cvtps_epi64_512_rd", cvtps_epi64_512_rd, 0},
    {"cvtps_epi64_512_ru", cvtps_epi64_512_ru, 0},
    {"cvtps_epi64_512_rz", cvtps_epi64_512_rz, 0},
    {"cvtps_epu64_128", cvtps_epu64_128, 0},
    {"cvtps_epu64_128_z", cvtps_epu64_128_z, 0},
    {"cvtps_epu64_256", cvtps_epu64_256, 0},
    {"cvtps_epu64_256_z", cvtps_epu64_256_z, 0},
    {"cvtps_epu64_512", cvtps_epu64_512, 0},
    {"cvtps_epu64_512_z", cvtps_epu64_512_z, 0},
    {"cvtps_epu64_512_cur", cvtps_epu64_512_cur, 0},
    {"cvtps_epu64_512_rn", cvtps_epu64_512_rn, 0},
    {"cvtps_epu64_512_rd", cvtps_epu64_512_rd, 0},
    {"cvtps_epu64_512_ru", cvtps_epu64_512_ru, 0},
    {"cvtps_epu64_512_rz", cvtps_epu64_512_rz, 0},
    {"cvtpd_epi32_128", cvtpd_epi32_128, 1},
    {"cvtpd_epi32_128_z", cvtpd_epi32_128_z, 1},
    {"cvtpd_epi32_512", cvtpd_epi32_512, 1},
    {"cvtpd_epi32_512_z", cvtpd_epi32_512_z, 1},
    {"cvtpd_epi32_512_cur", cvtpd_epi32_512_cur, 1},
    {"cvtpd_epi32_512_rn", cvtpd_epi32_512_rn, 1},
    {"cvtpd_epi32_512_rd", cvtpd_epi32_512_rd, 1},
    {"cvtpd_epi32_512_ru", cvtpd_epi32_512_ru, 1},
    {"cvtpd_epi32_512_rz", cvtpd_epi32_512_rz, 1},
    {"cvtpd_epu32_128", cvtpd_epu32_128, 1},
    {"cvtpd_epu32_128_z", cvtpd_epu32_128_z, 1},
    {"cvtpd_epu32_256", cvtpd_epu32_256, 1},
    {"cvtpd_epu32_256_z", cvtpd_epu32_256_z, 1},
    {"cvtpd_epu32_512", cvtpd_epu32_512, 1},
    {"cvtpd_epu32_512_z", cvtpd_epu32_512_z, 1},
    {"cvtpd_epu32_512_cur", cvtpd_epu32_512_cur, 1},
    {"cvtpd_epu32_512_rn", cvtpd_epu32_512_rn, 1},
    {"cvtpd_epu32_512_rd", cvtpd_epu32_512_rd, 1},
    {"cvtpd_epu32_512_ru", cvtpd_epu32_512_ru, 1},
    {"cvtpd_epu32_512_rz", cvtpd_epu32_512_rz, 1},
    {"cvtpd_epi64_128", cvtpd_epi64_128, 1},
    {"cvtpd_epi64_128_z", cvtpd_epi64_128_z, 1},
    {"cvtpd_epi64_256", cvtpd_epi64_256, 1},
    {"cvtpd_epi64_256_z", cvtpd_epi64_256_z, 1},
    {"cvtpd_epi64_512", cvtpd_epi64_512, 1},
    {"cvtpd_epi64_512_z", cvtpd_epi64_512_z, 1},
    {"cvtpd_epi64_512_cur", cvtpd_epi64_512_cur, 1},
    {"cvtpd_epi64_512_rn", cvtpd_epi64_512_rn, 1},
    {"cvtpd_epi64_512_rd", cvtpd_epi64_512_rd, 1},
    {"cvtpd_epi64_512_ru", cvtpd_epi64_512_ru, 1},
    {"cvtpd_epi64_512_rz", cvtpd_epi64_512_rz, 1},
    {"cvtpd_epu64_128", cvtpd_epu64_128, 1},
    {"cvtpd_epu64_128_z", cvtpd_epu64_128_z, 1},
    {"cvtpd_epu64_256", cvtpd_epu64_256, 1},
    {"cvtpd_epu64_256_z", cvtpd_epu64_256_z, 1},
    {"cvtpd_epu64_512", cvtpd_epu64_512, 1},
    {"cvtpd_epu64_512_z", cvtpd_epu64_512_z, 1},
    {"cvtpd_epu64_512_cur", cvtpd_epu64_512_cur, 1},
    {"cvtpd_epu64_512_rn", cvtpd_epu64_512_rn, 1},
    {"cvtpd_epu64_512_rd", cvtpd_epu64_512_rd, 1},
    {"cvtpd_epu64_512_ru", cvtpd_epu64_512_ru, 1},
    {"cvtpd_epu64_512_rz", cvtpd_epu64_512_rz, 1},
    {"cvttps_epi32_128", cvttps_epi32_128, 0},
    {"cvttps_epi32_128_z", cvttps_epi32_128_z, 0},
    {"cvttps_epi32_512", cvttps_epi32_512, 0},
    {"cvttps_epi32_512_z", cvttps_epi32_512_z, 0},
    {"cvttps_epi32_512_cur", cvttps_epi32_512_cur, 0},
    {"cvttps_epi32_512_sae", cvttps_epi32_512_sae, 0},
    {"cvttps_epu32_128", cvttps_epu32_128, 0},
    {"cvttps_epu32_128_z", cvttps_epu32_128_z, 0},
    {"cvttps_epu32_256", cvttps_epu32_256, 0},
    {"cvttps_epu32_256_z", cvttps_epu32_256_z, 0},
    {"cvttps_epu32_512", cvttps_epu32_512, 0},
    {"cvttps_epu32_512_z", cvttps_epu32_512_z, 0},
    {"cvttps_epu32_512_cur", cvttps_epu32_512_cur, 0},
    {"cvttps_epu32_512_sae", cvttps_epu32_512_sae, 0},
    {"cvttps_epi64_128", cvttps_epi64_128, 0},
    {"cvttps_epi64_128_z", cvttps_epi64_128_z, 0},
    {"cvttps_epi64_256", cvttps_epi64_256, 0},
    {"cvttps_epi64_256_z", cvttps_epi64_256_z, 0},
    {"cvttps_epi64_512", cvttps_epi64_512, 0},
    {"cvttps_epi64_512_z", cvttps_epi64_512_z, 0},
    {"cvttps_epi64_512_cur", cvttps_epi64_512_cur, 0},
    {"cvttps_epi64_512_sae", cvttps_epi64_512_sae, 0},
    {"cvttps_epu64_128", cvttps_epu64_128, 0},
    {"cvttps_epu64_128_z", cvttps_epu64_128_z, 0},
    {"cvttps_epu64_256", cvttps_epu64_256, 0},
    {"cvttps_epu64_256_z", cvttps_epu64_256_z, 0},
    {"cvttps_epu64_512", cvttps_epu64_512, 0},
    {"cvttps_epu64_512_z", cvttps_epu64_512_z, 0},
    {"cvttps_epu64_512_cur", cvttps_epu64_512_cur, 0},
    {"cvttps_epu64_512_sae", cvttps_epu64_512_sae, 0},
    {"cvttpd_epi32_128", cvttpd_epi32_128, 1},
    {"cvttpd_epi32_128_z", cvttpd_epi32_128_z, 1},
    {"cvttpd_epi32_512", cvttpd_epi32_512, 1},
    {"cvttpd_epi32_512_z", cvttpd_epi32_512_z, 1},
    {"cvttpd_epi32_512_cur", cvttpd_epi32_512_cur, 1},
    {"cvttpd_epi32_512_sae", cvttpd_epi32_512_sae, 1},
    {"cvttpd_epu32_128", cvttpd_epu32_128, 1},
    {"cvttpd_epu32_128_z", cvttpd_epu32_128_z, 1},
    {"cvttpd_epu32_256", cvttpd_epu32_256, 1},
    {"cvttpd_epu32_256_z", cvttpd_epu32_256_z, 1},
    {"cvttpd_epu32_512", cvttpd_epu32_512, 1},
    {"cvttpd_epu32_512_z", cvttpd_epu32_512_z, 1},
    {"cvttpd_epu32_512_cur", cvttpd_epu32_512_cur, 1},
    {"cvttpd_epu32_512_sae", cvttpd_epu32_512_sae, 1},
    {"cvttpd_epi64_128", cvttpd_epi64_128, 1},
    {"cvttpd_epi64_128_z", cvttpd_epi64_128_z, 1},
    {"cvttpd_epi64_256", cvttpd_epi64_256, 1},
    {"cvttpd_epi64_256_z", cvttpd_epi64_256_z, 1},
    {"cvttpd_epi64_512", cvttpd_epi64_512, 1},
    {"cvttpd_epi64_512_z", cvttpd_epi64_512_z, 1},
    {"cvttpd_epi64_512_cur", cvttpd_epi64_512_cur, 1},
    {"cvttpd_epi64_512_sae", cvttpd_epi64_512_sae, 1},
    {"cvttpd_epu64_128", cvttpd_epu64_128, 1},
    {"cvttpd_epu64_128_z", cvttpd_epu64_128_z, 1},
    {"cvttpd_epu64_256", cvttpd_epu64_256, 1},
    {"cvttpd_epu64_256_z", cvttpd_epu64_256_z, 1},
    {"cvttpd_epu64_512", cvttpd_epu64_512, 1},
    {"cvttpd_epu64_512_z", cvttpd_epu64_512_z, 1},
    {"cvttpd_epu64_512_cur", cvttpd_epu64_512_cur, 1},
    {"cvttpd_epu64_512_sae", cvttpd_epu64_512_sae, 1},
    {"cvtpd_ps_128", cvtpd_ps_128, 1},
    {"cvtpd_ps_512", cvtpd_ps_512, 1},
    {"cvtpd_ps_512_cur", cvtpd_ps_512_cur, 1},
    {"cvtpd_ps_512_rn", cvtpd_ps_512_rn, 1},
    {"cvtpd_ps_512_rd", cvtpd_ps_512_rd, 1},
    {"cvtpd_ps_512_ru", cvtpd_ps_512_ru, 1},
    {"cvtpd_ps_512_rz", cvtpd_ps_512_rz, 1},
    {"cvtps_pd_512_cur", cvtps_pd_512_cur, 0},
    {"cvtps_pd_512_sae", cvtps_pd_512_sae, 0},
    {"cvtsd_ss_cur", cvtsd_ss_cur, 1},
    {"cvtsd_ss_rn", cvtsd_ss_rn, 1},
    {"cvtsd_ss_rd", cvtsd_ss_rd, 1},
    {"cvtsd_ss_ru", cvtsd_ss_ru, 1},
    {"cvtsd_ss_rz", cvtsd_ss_rz, 1},
    {"cvtss_sd_cur", cvtss_sd_cur, 0},
    {"cvtss_sd_sae", cvtss_sd_sae, 0},
    {"cvtss_i32_cur", cvtss_i32_cur, 0},
    {"cvtss_i32_rn", cvtss_i32_rn, 0},
    {"cvtss_i32_rd", cvtss_i32_rd, 0},
    {"cvtss_i32_ru", cvtss_i32_ru, 0},
    {"cvtss_i32_rz", cvtss_i32_rz, 0},
    {"cvttss_i32_cur", cvttss_i32_cur, 0},
    {"cvttss_i32_sae", cvttss_i32_sae, 0},
    {"cvtss_u32_cur", cvtss_u32_cur, 0},
    {"cvtss_u32_rn", cvtss_u32_rn, 0},
    {"cvtss_u32_rd", cvtss_u32_rd, 0},
    {"cvtss_u32_ru", cvtss_u32_ru, 0},
    {"cvtss_u32_rz", cvtss_u32_rz, 0},
    {"cvttss_u32_cur", cvttss_u32_cur, 0},
    {"cvttss_u32_sae", cvttss_u32_sae, 0},
    {"cvtsd_i32_cur", cvtsd_i32_cur, 1},
    {"cvtsd_i32_rn", cvtsd_i32_rn, 1},
    {"cvtsd_i32_rd", cvtsd_i32_rd, 1},
    {"cvtsd_i32_ru", cvtsd_i32_ru, 1},
    {"cvtsd_i32_rz", cvtsd_i32_rz, 1},
    {"cvttsd_i32_cur", cvttsd_i32_cur, 1},
    {"cvttsd_i32_sae", cvttsd_i32_sae, 1},
    {"cvtsd_u32_cur", cvtsd_u32_cur, 1},
    {"cvtsd_u32_rn", cvtsd_u32_rn, 1},
    {"cvtsd_u32_rd", cvtsd_u32_rd, 1},
    {"cvtsd_u32_ru", cvtsd_u32_ru, 1},
    {"cvtsd_u32_rz", cvtsd_u32_rz, 1},
    {"cvttsd_u32_cur", cvttsd_u32_cur, 1},
    {"cvttsd_u32_sae", cvttsd_u32_sae, 1},
    {"cvti32_ss_cur", cvti32_ss_cur, 0},
    {"cvti32_ss_rn", cvti32_ss_rn, 0},
    {"cvti32_ss_rd", cvti32_ss_rd, 0},
    {"cvti32_ss_ru", cvti32_ss_ru, 0},
    {"cvti32_ss_rz", cvti32_ss_rz, 0},
    {"cvtu32_ss_cur", cvtu32_ss_cur, 0},
    {"cvtu32_ss_rn", cvtu32_ss_rn, 0},
    {"cvtu32_ss_rd", cvtu32_ss_rd, 0},
    {"cvtu32_ss_ru", cvtu32_ss_ru, 0},
    {"cvtu32_ss_rz", cvtu32_ss_rz, 0},
    {"cvtepi32_ps512_cur", cvtepi32_ps512_cur, 0},
    {"cvtepi64_ps512_cur", cvtepi64_ps512_cur, 0},
    {"cvtepi64_pd512_cur", cvtepi64_pd512_cur, 1},
    {"cvtepu32_ps512_cur", cvtepu32_ps512_cur, 0},
    {"cvtepu64_ps512_cur", cvtepu64_ps512_cur, 0},
    {"cvtepu64_pd512_cur", cvtepu64_pd512_cur, 1},
    {"cvtepi32_ps512_rn", cvtepi32_ps512_rn, 0},
    {"cvtepi64_ps512_rn", cvtepi64_ps512_rn, 0},
    {"cvtepi64_pd512_rn", cvtepi64_pd512_rn, 1},
    {"cvtepu32_ps512_rn", cvtepu32_ps512_rn, 0},
    {"cvtepu64_ps512_rn", cvtepu64_ps512_rn, 0},
    {"cvtepu64_pd512_rn", cvtepu64_pd512_rn, 1},
    {"cvtepi32_ps512_rd", cvtepi32_ps512_rd, 0},
    {"cvtepi64_ps512_rd", cvtepi64_ps512_rd, 0},
    {"cvtepi64_pd512_rd", cvtepi64_pd512_rd, 1},
    {"cvtepu32_ps512_rd", cvtepu32_ps512_rd, 0},
    {"cvtepu64_ps512_rd", cvtepu64_ps512_rd, 0},
    {"cvtepu64_pd512_rd", cvtepu64_pd512_rd, 1},
    {"cvtepi32_ps512_ru", cvtepi32_ps512_ru, 0},
    {"cvtepi64_ps512_ru", cvtepi64_ps512_ru, 0},
    {"cvtepi64_pd512_ru", cvtepi64_pd512_ru, 1},
    {"cvtepu32_ps512_ru", cvtepu32_ps512_ru, 0},
    {"cvtepu64_ps512_ru", cvtepu64_ps512_ru, 0},
    {"cvtepu64_pd512_ru", cvtepu64_pd512_ru, 1},
    {"cvtepi32_ps512_rz", cvtepi32_ps512_rz, 0},
    {"cvtepi64_ps512_rz", cvtepi64_ps512_rz, 0},
    {"cvtepi64_pd512_rz", cvtepi64_pd512_rz, 1},
    {"cvtepu32_ps512_rz", cvtepu32_ps512_rz, 0},
    {"cvtepu64_ps512_rz", cvtepu64_ps512_rz, 0},
    {"cvtepu64_pd512_rz", cvtepu64_pd512_rz, 1},
    {"cvtepi64_ps128", cvtepi64_ps128, 0},
    {"cvtepi64_ps128z", cvtepi64_ps128z, 0},
    {"cvtepu64_ps128", cvtepu64_ps128, 0},
    {"cvtepu64_ps128z", cvtepu64_ps128z, 0}};
int main(void) {
  run_ops(ops, COUNTOF(ops), 300, prep_cvt);
  return 0;
}
