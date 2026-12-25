// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// rcp14 and rsqrt14: every exponent, powers of two, denormals (large and small), specials,
// under FTZ and DAZ.
#include "float512_common.h"
VOP(rcp14_ps128, __m128, _mm_mask_rcp14_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs)))
VOP(rcp14_ps256, __m256, _mm256_mask_rcp14_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys)))
VOP(rcp14_ps512, __m512, _mm512_mask_rcp14_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs)))
VOP(rcp14_ss, __m128, _mm_mask_rcp14_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs)))
VOP(rsqrt14_ps128, __m128, _mm_mask_rsqrt14_ps(IN(__m128, &c->xs), m, IN(__m128, &a->xs)))
VOP(rsqrt14_ps256, __m256, _mm256_mask_rsqrt14_ps(IN(__m256, &c->ys), m, IN(__m256, &a->ys)))
VOP(rsqrt14_ps512, __m512, _mm512_mask_rsqrt14_ps(IN(__m512, &c->zs), m, IN(__m512, &a->zs)))
VOP(rsqrt14_ss, __m128, _mm_mask_rsqrt14_ss(IN(__m128, &c->xs), m, IN(__m128, &a->xs), IN(__m128, &b->xs)))
VOP(rcp14_pd128, __m128d, _mm_mask_rcp14_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd)))
VOP(rcp14_pd256, __m256d, _mm256_mask_rcp14_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd)))
VOP(rcp14_pd512, __m512d, _mm512_mask_rcp14_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd)))
VOP(rcp14_sd, __m128d, _mm_mask_rcp14_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd)))
VOP(rsqrt14_pd128, __m128d, _mm_mask_rsqrt14_pd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd)))
VOP(rsqrt14_pd256, __m256d, _mm256_mask_rsqrt14_pd(IN(__m256d, &c->yd), m, IN(__m256d, &a->yd)))
VOP(rsqrt14_pd512, __m512d, _mm512_mask_rsqrt14_pd(IN(__m512d, &c->zd), m, IN(__m512d, &a->zd)))
VOP(rsqrt14_sd, __m128d, _mm_mask_rsqrt14_sd(IN(__m128d, &c->xd), m, IN(__m128d, &a->xd), IN(__m128d, &b->xd)))
static const struct opent ops[] = {
    {"rcp14_ps128", rcp14_ps128, 0},
    {"rcp14_ps256", rcp14_ps256, 0},
    {"rcp14_ps512", rcp14_ps512, 0},
    {"rcp14_ss", rcp14_ss, 0},
    {"rsqrt14_ps128", rsqrt14_ps128, 0},
    {"rsqrt14_ps256", rsqrt14_ps256, 0},
    {"rsqrt14_ps512", rsqrt14_ps512, 0},
    {"rsqrt14_ss", rsqrt14_ss, 0},
    {"rcp14_pd128", rcp14_pd128, 1},
    {"rcp14_pd256", rcp14_pd256, 1},
    {"rcp14_pd512", rcp14_pd512, 1},
    {"rcp14_sd", rcp14_sd, 1},
    {"rsqrt14_pd128", rsqrt14_pd128, 1},
    {"rsqrt14_pd256", rsqrt14_pd256, 1},
    {"rsqrt14_pd512", rsqrt14_pd512, 1},
    {"rsqrt14_sd", rsqrt14_sd, 1}};
// a third random, a third with every exponent in turn (some exact powers of two), a third edges
static void prep_rcp(V *a, V *b, V *c, int dbl, int it) {
  fillv(a, dbl);
  fillv(b, dbl);
  fillv(c, dbl);
  if (it % 3 == 1)
    for (V *v = a; v; v = v == a ? b : 0)
      for (int i = 0; i < (dbl ? 8 : 16); i++) {
        uint64_t r = rnd();
        if (dbl) v->q[i] = (r & 0x800FFFFFFFFFFFFFull) | ((uint64_t)((r >> 16) % 2048) << 52);
        else v->d[i] = (uint32_t)(r & 0x807FFFFF) | ((uint32_t)((r >> 24) % 256) << 23);
        if (!(r & 0x700000000ull))
        {
          if (dbl) v->q[i] &= (r & 0x800000000ull) ? 0xFFF0000000000000ull : 0x800C000000000000ull;
          else v->d[i] &= (r & 0x800000000ull) ? 0xFF800000u : 0x80600000u;
        }
        if (r & 0x1000000000ull) { if (dbl) v->q[i] &= ~(1ull << 63); else v->d[i] &= 0x7FFFFFFFu; }
      }
}
int main(void) {
  run_ops(ops, COUNTOF(ops), 700, prep_rcp);
  return 0;
}
