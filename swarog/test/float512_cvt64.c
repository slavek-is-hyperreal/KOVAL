// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Scalar conversions from and to 64-bit integers (64-bit mode only).
#include "float512_common.h"
static void prep_cvt(V *a, V *b, V *c, int dbl, int it) {
  if (it % 3 == 0) filli(a->q, 8); else fillv(a, dbl);
  fillv(b, dbl);
  fillv(c, dbl);
}
VOP(cvtss_i64_cur, long long, _mm_cvt_roundss_i64(IN(__m128, &a->xs), 4))
VOP(cvtss_i64_rn, long long, _mm_cvt_roundss_i64(IN(__m128, &a->xs), 8))
VOP(cvtss_i64_rd, long long, _mm_cvt_roundss_i64(IN(__m128, &a->xs), 9))
VOP(cvtss_i64_ru, long long, _mm_cvt_roundss_i64(IN(__m128, &a->xs), 10))
VOP(cvtss_i64_rz, long long, _mm_cvt_roundss_i64(IN(__m128, &a->xs), 11))
VOP(cvttss_i64_cur, long long, _mm_cvtt_roundss_i64(IN(__m128, &a->xs), 4))
VOP(cvttss_i64_sae, long long, _mm_cvtt_roundss_i64(IN(__m128, &a->xs), 8))
VOP(cvtss_u64_cur, unsigned long long, _mm_cvt_roundss_u64(IN(__m128, &a->xs), 4))
VOP(cvtss_u64_rn, unsigned long long, _mm_cvt_roundss_u64(IN(__m128, &a->xs), 8))
VOP(cvtss_u64_rd, unsigned long long, _mm_cvt_roundss_u64(IN(__m128, &a->xs), 9))
VOP(cvtss_u64_ru, unsigned long long, _mm_cvt_roundss_u64(IN(__m128, &a->xs), 10))
VOP(cvtss_u64_rz, unsigned long long, _mm_cvt_roundss_u64(IN(__m128, &a->xs), 11))
VOP(cvttss_u64_cur, unsigned long long, _mm_cvtt_roundss_u64(IN(__m128, &a->xs), 4))
VOP(cvttss_u64_sae, unsigned long long, _mm_cvtt_roundss_u64(IN(__m128, &a->xs), 8))
VOP(cvtsd_i64_cur, long long, _mm_cvt_roundsd_i64(IN(__m128d, &a->xd), 4))
VOP(cvtsd_i64_rn, long long, _mm_cvt_roundsd_i64(IN(__m128d, &a->xd), 8))
VOP(cvtsd_i64_rd, long long, _mm_cvt_roundsd_i64(IN(__m128d, &a->xd), 9))
VOP(cvtsd_i64_ru, long long, _mm_cvt_roundsd_i64(IN(__m128d, &a->xd), 10))
VOP(cvtsd_i64_rz, long long, _mm_cvt_roundsd_i64(IN(__m128d, &a->xd), 11))
VOP(cvttsd_i64_cur, long long, _mm_cvtt_roundsd_i64(IN(__m128d, &a->xd), 4))
VOP(cvttsd_i64_sae, long long, _mm_cvtt_roundsd_i64(IN(__m128d, &a->xd), 8))
VOP(cvtsd_u64_cur, unsigned long long, _mm_cvt_roundsd_u64(IN(__m128d, &a->xd), 4))
VOP(cvtsd_u64_rn, unsigned long long, _mm_cvt_roundsd_u64(IN(__m128d, &a->xd), 8))
VOP(cvtsd_u64_rd, unsigned long long, _mm_cvt_roundsd_u64(IN(__m128d, &a->xd), 9))
VOP(cvtsd_u64_ru, unsigned long long, _mm_cvt_roundsd_u64(IN(__m128d, &a->xd), 10))
VOP(cvtsd_u64_rz, unsigned long long, _mm_cvt_roundsd_u64(IN(__m128d, &a->xd), 11))
VOP(cvttsd_u64_cur, unsigned long long, _mm_cvtt_roundsd_u64(IN(__m128d, &a->xd), 4))
VOP(cvttsd_u64_sae, unsigned long long, _mm_cvtt_roundsd_u64(IN(__m128d, &a->xd), 8))
VOP(cvti64_ss_cur, __m128, _mm_cvt_roundi64_ss(IN(__m128, &b->xs), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 4))
VOP(cvti64_ss_rn, __m128, _mm_cvt_roundi64_ss(IN(__m128, &b->xs), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 8))
VOP(cvti64_ss_rd, __m128, _mm_cvt_roundi64_ss(IN(__m128, &b->xs), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 9))
VOP(cvti64_ss_ru, __m128, _mm_cvt_roundi64_ss(IN(__m128, &b->xs), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 10))
VOP(cvti64_ss_rz, __m128, _mm_cvt_roundi64_ss(IN(__m128, &b->xs), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 11))
VOP(cvtu64_ss_cur, __m128, _mm_cvt_roundu64_ss(IN(__m128, &b->xs), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 4))
VOP(cvtu64_ss_rn, __m128, _mm_cvt_roundu64_ss(IN(__m128, &b->xs), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 8))
VOP(cvtu64_ss_rd, __m128, _mm_cvt_roundu64_ss(IN(__m128, &b->xs), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 9))
VOP(cvtu64_ss_ru, __m128, _mm_cvt_roundu64_ss(IN(__m128, &b->xs), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 10))
VOP(cvtu64_ss_rz, __m128, _mm_cvt_roundu64_ss(IN(__m128, &b->xs), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 11))
VOP(cvti64_sd_cur, __m128d, _mm_cvt_roundi64_sd(IN(__m128d, &b->xd), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 4))
VOP(cvti64_sd_rn, __m128d, _mm_cvt_roundi64_sd(IN(__m128d, &b->xd), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 8))
VOP(cvti64_sd_rd, __m128d, _mm_cvt_roundi64_sd(IN(__m128d, &b->xd), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 9))
VOP(cvti64_sd_ru, __m128d, _mm_cvt_roundi64_sd(IN(__m128d, &b->xd), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 10))
VOP(cvti64_sd_rz, __m128d, _mm_cvt_roundi64_sd(IN(__m128d, &b->xd), IN(__typeof__((long long)a->q[0]), &a->q[0]) , 11))
VOP(cvtu64_sd_cur, __m128d, _mm_cvt_roundu64_sd(IN(__m128d, &b->xd), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 4))
VOP(cvtu64_sd_rn, __m128d, _mm_cvt_roundu64_sd(IN(__m128d, &b->xd), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 8))
VOP(cvtu64_sd_rd, __m128d, _mm_cvt_roundu64_sd(IN(__m128d, &b->xd), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 9))
VOP(cvtu64_sd_ru, __m128d, _mm_cvt_roundu64_sd(IN(__m128d, &b->xd), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 10))
VOP(cvtu64_sd_rz, __m128d, _mm_cvt_roundu64_sd(IN(__m128d, &b->xd), IN(__typeof__((unsigned long long)a->q[0]), &a->q[0]) , 11))
static const struct opent ops[] = {
    {"cvtss_i64_cur", cvtss_i64_cur, 0},
    {"cvtss_i64_rn", cvtss_i64_rn, 0},
    {"cvtss_i64_rd", cvtss_i64_rd, 0},
    {"cvtss_i64_ru", cvtss_i64_ru, 0},
    {"cvtss_i64_rz", cvtss_i64_rz, 0},
    {"cvttss_i64_cur", cvttss_i64_cur, 0},
    {"cvttss_i64_sae", cvttss_i64_sae, 0},
    {"cvtss_u64_cur", cvtss_u64_cur, 0},
    {"cvtss_u64_rn", cvtss_u64_rn, 0},
    {"cvtss_u64_rd", cvtss_u64_rd, 0},
    {"cvtss_u64_ru", cvtss_u64_ru, 0},
    {"cvtss_u64_rz", cvtss_u64_rz, 0},
    {"cvttss_u64_cur", cvttss_u64_cur, 0},
    {"cvttss_u64_sae", cvttss_u64_sae, 0},
    {"cvtsd_i64_cur", cvtsd_i64_cur, 1},
    {"cvtsd_i64_rn", cvtsd_i64_rn, 1},
    {"cvtsd_i64_rd", cvtsd_i64_rd, 1},
    {"cvtsd_i64_ru", cvtsd_i64_ru, 1},
    {"cvtsd_i64_rz", cvtsd_i64_rz, 1},
    {"cvttsd_i64_cur", cvttsd_i64_cur, 1},
    {"cvttsd_i64_sae", cvttsd_i64_sae, 1},
    {"cvtsd_u64_cur", cvtsd_u64_cur, 1},
    {"cvtsd_u64_rn", cvtsd_u64_rn, 1},
    {"cvtsd_u64_rd", cvtsd_u64_rd, 1},
    {"cvtsd_u64_ru", cvtsd_u64_ru, 1},
    {"cvtsd_u64_rz", cvtsd_u64_rz, 1},
    {"cvttsd_u64_cur", cvttsd_u64_cur, 1},
    {"cvttsd_u64_sae", cvttsd_u64_sae, 1},
    {"cvti64_ss_cur", cvti64_ss_cur, 0},
    {"cvti64_ss_rn", cvti64_ss_rn, 0},
    {"cvti64_ss_rd", cvti64_ss_rd, 0},
    {"cvti64_ss_ru", cvti64_ss_ru, 0},
    {"cvti64_ss_rz", cvti64_ss_rz, 0},
    {"cvtu64_ss_cur", cvtu64_ss_cur, 0},
    {"cvtu64_ss_rn", cvtu64_ss_rn, 0},
    {"cvtu64_ss_rd", cvtu64_ss_rd, 0},
    {"cvtu64_ss_ru", cvtu64_ss_ru, 0},
    {"cvtu64_ss_rz", cvtu64_ss_rz, 0},
    {"cvti64_sd_cur", cvti64_sd_cur, 1},
    {"cvti64_sd_rn", cvti64_sd_rn, 1},
    {"cvti64_sd_rd", cvti64_sd_rd, 1},
    {"cvti64_sd_ru", cvti64_sd_ru, 1},
    {"cvti64_sd_rz", cvti64_sd_rz, 1},
    {"cvtu64_sd_cur", cvtu64_sd_cur, 1},
    {"cvtu64_sd_rn", cvtu64_sd_rn, 1},
    {"cvtu64_sd_rd", cvtu64_sd_rd, 1},
    {"cvtu64_sd_ru", cvtu64_sd_ru, 1},
    {"cvtu64_sd_rz", cvtu64_sd_rz, 1}};
int main(void) {
  run_ops(ops, COUNTOF(ops), 300, prep_cvt);
  return 0;
}
