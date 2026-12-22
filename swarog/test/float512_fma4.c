// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// FMA4 intrinsics lowered for a CPU without FMA. Intel SDE has no FMA4, so the oracle build
// (-DORACLE_FMA3) computes the same operations with the FMA3 intrinsics: the same exact value,
// rounding and NaN rules.
#include "float512_common.h"
#include <x86intrin.h>
typedef union { uint32_t d[8]; uint64_t q[4]; __m256 ps; __m256d pd; __m128 xs; __m128d xd; } W4;
#ifdef ORACLE_FMA3
#define P(f4, f3) f3
#define SS(a, b, c) _mm_move_ss(_mm_setzero_ps(), _mm_fmadd_ss(a, b, c))
#define SD(a, b, c) _mm_move_sd(_mm_setzero_pd(), _mm_fmadd_sd(a, b, c))
#else
#define P(f4, f3) f4
#define SS(a, b, c) _mm_macc_ss(a, b, c)
#define SD(a, b, c) _mm_macc_sd(a, b, c)
#endif
#define OP(name, type, expr)                                                               \
  __attribute__((noinline)) static uint64_t name(const W4 *a, const W4 *b, const W4 *c, uint64_t h) { \
    type x = *(const volatile type *)a, y = *(const volatile type *)b, w = *(const volatile type *)c; \
    type r = expr;                                                                         \
    return hbytes(h, &r, sizeof r);                                                        \
  }
OP(macc_ps256, __m256, P(_mm256_macc_ps, _mm256_fmadd_ps)(x, y, w))
OP(msub_ps256, __m256, P(_mm256_msub_ps, _mm256_fmsub_ps)(x, y, w))
OP(nmacc_pd256, __m256d, P(_mm256_nmacc_pd, _mm256_fnmadd_pd)(x, y, w))
OP(nmsub_pd128, __m128d, P(_mm_nmsub_pd, _mm_fnmsub_pd)(x, y, w))
OP(macc_ps128, __m128, P(_mm_macc_ps, _mm_fmadd_ps)(x, y, w))
OP(maddsub_ps256, __m256, P(_mm256_maddsub_ps, _mm256_fmaddsub_ps)(x, y, w))
OP(msubadd_pd128, __m128d, P(_mm_msubadd_pd, _mm_fmsubadd_pd)(x, y, w))
OP(macc_ss, __m128, SS(x, y, w))
OP(macc_sd, __m128d, SD(x, y, w))
static const struct { const char *n; uint64_t (*f)(const W4 *, const W4 *, const W4 *, uint64_t); int dbl; } ops[] = {
    {"macc_ps256", macc_ps256, 0}, {"msub_ps256", msub_ps256, 0}, {"nmacc_pd256", nmacc_pd256, 1},
    {"nmsub_pd128", nmsub_pd128, 1}, {"macc_ps128", macc_ps128, 0}, {"maddsub_ps256", maddsub_ps256, 0},
    {"msubadd_pd128", msubadd_pd128, 1}, {"macc_ss", macc_ss, 0}, {"macc_sd", macc_sd, 1}};
int main(void) {
  for (unsigned k = 0; k < COUNTOF(ops); k++) {
    uint64_t h = SEED;
    rng_state = 0xABCDEF + k;
    for (int it = 0; it < 3000; it++) {
      W4 a, b, c;
      if (ops[k].dbl) { fill64(a.q, 4); fill64(b.q, 4); fill64(c.q, 4); }
      else { fill32(a.d, 8); fill32(b.d, 8); fill32(c.d, 8); }
      // the exact f64 lowering documents its limit under other rounding modes: nearest only
      h = ops[k].f(&a, &b, &c, h);
    }
    printf("%s %016llx\n", ops[k].n, (unsigned long long)h);
  }
  return 0;
}
