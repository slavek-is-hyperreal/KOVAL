// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: complex multiply and multiply-add of half pairs, plain and conjugate, all
// widths, masks, static rounding; seven MXCSR modes. The inputs never make the case Intel SDE
// 10.17 gets wrong (0 * infinity with a NaN addend): a block has either NaNs or infinities,
// not both. That case has its own program, fp16b_complexnan.c.
#include "fp16b_common.h"

#define M8 (__mmask8)m
#define M16 (__mmask16)m
#define X(n) IN(__m128h, &a[n])
#define Y(n) IN(__m256h, &a[n])
#define Z(n) IN(__m512h, &a[n])
#define CX IN(__m128h, c)
#define CY IN(__m256h, c)
#define CZ IN(__m512h, c)
#define RN (_MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC)
#define RD (_MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC)
#define RU (_MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC)
#define RZ (_MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC)

#define PACKED(K, P, R, V, C, M)                                                          \
  HOP(K##mul##P, R, _mm##V##_f##K##mul_pch(C(0), C(1)))                                   \
  HOP(K##mulm##P, R, _mm##V##_mask_f##K##mul_pch(IN(R, c), M, C(0), C(1)))                \
  HOP(K##mulz##P, R, _mm##V##_maskz_f##K##mul_pch(M, C(0), C(1)))
#define PACKEDA(K, P, R, V, C, CC, M)                                                     \
  HOP(K##add##P, R, _mm##V##_f##K##madd_pch(C(0), C(1), CC))                              \
  HOP(K##addm##P, R, _mm##V##_mask_f##K##madd_pch(C(0), M, C(1), CC))                     \
  HOP(K##add3##P, R, _mm##V##_mask3_f##K##madd_pch(C(0), C(1), CC, M))                    \
  HOP(K##addz##P, R, _mm##V##_maskz_f##K##madd_pch(M, C(0), C(1), CC))
// K: empty for the plain forms, c for the conjugate ones
#define ALL(K)                                                                            \
  PACKED(K, 128, __m128h, , X, M8) PACKED(K, 256, __m256h, 256, Y, M8)                    \
  PACKED(K, 512, __m512h, 512, Z, M16)                                                    \
  PACKEDA(K, 128, __m128h, , X, CX, M8) PACKEDA(K, 256, __m256h, 256, Y, CY, M8)          \
  PACKEDA(K, 512, __m512h, 512, Z, CZ, M16)                                               \
  HOP(K##muls, __m128h, _mm_f##K##mul_sch(X(0), X(1)))                                    \
  HOP(K##mulsm, __m128h, _mm_mask_f##K##mul_sch(CX, M8, X(0), X(1)))                      \
  HOP(K##mulsz, __m128h, _mm_maskz_f##K##mul_sch(M8, X(0), X(1)))                         \
  HOP(K##adds, __m128h, _mm_f##K##madd_sch(X(0), X(1), CX))                               \
  HOP(K##addsm, __m128h, _mm_mask_f##K##madd_sch(X(0), M8, X(1), CX))                     \
  HOP(K##adds3, __m128h, _mm_mask3_f##K##madd_sch(X(0), X(1), CX, M8))                    \
  HOP(K##addsz, __m128h, _mm_maskz_f##K##madd_sch(M8, X(0), X(1), CX))
ALL() ALL(c)
#define ROUND(K, N, R)                                                                    \
  HOP(K##mulr##N, __m512h, _mm512_f##K##mul_round_pch(Z(0), Z(1), R))                     \
  HOP(K##mulmr##N, __m512h, _mm512_mask_f##K##mul_round_pch(CZ, M16, Z(0), Z(1), R))      \
  HOP(K##addr##N, __m512h, _mm512_f##K##madd_round_pch(Z(0), Z(1), CZ, R))                \
  HOP(K##addzr##N, __m512h, _mm512_maskz_f##K##madd_round_pch(M16, Z(0), Z(1), CZ, R))    \
  HOP(K##mulsr##N, __m128h, _mm_f##K##mul_round_sch(X(0), X(1), R))                       \
  HOP(K##mulszr##N, __m128h, _mm_maskz_f##K##mul_round_sch(M8, X(0), X(1), R))            \
  HOP(K##addsr##N, __m128h, _mm_f##K##madd_round_sch(X(0), X(1), CX, R))                  \
  HOP(K##addsmr##N, __m128h, _mm_mask_f##K##madd_round_sch(X(0), M8, X(1), CX, R))        \
  HOP(K##addszr##N, __m128h, _mm_maskz_f##K##madd_round_sch(M8, X(0), X(1), CX, R))
ROUND(, 0, RN) ROUND(, 1, RD) ROUND(, 2, RU) ROUND(, 3, RZ)
ROUND(c, 0, RN) ROUND(c, 1, RD) ROUND(c, 2, RU) ROUND(c, 3, RZ)

struct e { const char *n; hf f; };
#define E(n) {#n, n},
#define EP(K, P) E(K##mul##P) E(K##mulm##P) E(K##mulz##P) E(K##add##P) E(K##addm##P) E(K##add3##P) E(K##addz##P)
#define ES(K) E(K##muls) E(K##mulsm) E(K##mulsz) E(K##adds) E(K##addsm) E(K##adds3) E(K##addsz)
#define ER(K, N) E(K##mulr##N) E(K##mulmr##N) E(K##addr##N) E(K##addzr##N) E(K##mulsr##N) E(K##mulszr##N) \
  E(K##addsr##N) E(K##addsmr##N) E(K##addszr##N)
static const struct e ops[] = {EP(, 128) EP(, 256) EP(, 512) EP(c, 128) EP(c, 256) EP(c, 512) ES() ES(c)
  ER(, 0) ER(, 1) ER(, 2) ER(, 3) ER(c, 0) ER(c, 1) ER(c, 2) ER(c, 3)};

static uint16_t pick(int nans) { // nans: may be NaN but never infinite; else the reverse
  for (;;) {
    uint16_t v = rnd_half();
    if ((v & 0x7C00) != 0x7C00 || ((v & 0x3FF) != 0) == nans)
      return v;
  }
}

int main(void) {
  H ab[2], c;
  for (unsigned k = 0; k < COUNTOF(ops); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x9E3779B97F4A7C15ull + 977 * (k + 1);
      for (int it = 0; it < 400; it++) {
        int nans = it & 1;
        for (int i = 0; i < 32; i++) {
          ab[0].h[i] = pick(nans);
          ab[1].h[i] = pick(nans);
          c.h[i] = pick(nans);
          if (it % 8 == 2 && (rnd() & 1)) // near the negated product: the steps cancel
            c.h[i] = ab[0].h[i] ^ 0x8000, ab[1].h[i & ~1] = 0x3C00 + (uint16_t)(rnd() % 3) - 1;
        }
        h = call1(h, ops[k].f, ab, &c, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", ops[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
