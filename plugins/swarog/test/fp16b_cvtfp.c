// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: conversions between half and float / double. Every half value goes through
// every conversion from half. To half: for every pair of neighbouring halves (both signs) the
// lower one, the value halfway and one unit of the source format on each side of it (what a
// conversion that rounds twice gets wrong), then edge and random values. Seven MXCSR modes.
#include "fp16b_common.h"

#define A128H IN(__m128h, a)
#define A256H IN(__m256h, a)
#define M8 (__mmask8)m
#define M16 (__mmask16)m
#define RN (_MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC)
#define RD (_MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC)
#define RU (_MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC)
#define RZ (_MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC)
#define CUR _MM_FROUND_CUR_DIRECTION
#define SAE _MM_FROUND_NO_EXC

// ---- from half
HOP(ps128, __m128, _mm_cvtxph_ps(A128H))
HOP(ps128m, __m128, _mm_mask_cvtxph_ps(IN(__m128, c), M8, A128H))
HOP(ps128z, __m128, _mm_maskz_cvtxph_ps(M8, A128H))
HOP(ps256, __m256, _mm256_cvtxph_ps(A128H))
HOP(ps256m, __m256, _mm256_mask_cvtxph_ps(IN(__m256, c), M8, A128H))
HOP(ps512, __m512, _mm512_cvtxph_ps(A256H))
HOP(ps512m, __m512, _mm512_mask_cvtxph_ps(IN(__m512, c), M16, A256H))
HOP(ps512z, __m512, _mm512_maskz_cvtx_roundph_ps(M16, A256H, SAE))
HOP(pd128, __m128d, _mm_cvtph_pd(A128H))
HOP(pd128m, __m128d, _mm_mask_cvtph_pd(IN(__m128d, c), M8, A128H))
HOP(pd256, __m256d, _mm256_cvtph_pd(A128H))
HOP(pd256z, __m256d, _mm256_maskz_cvtph_pd(M8, A128H))
HOP(pd512, __m512d, _mm512_cvtph_pd(A128H))
HOP(pd512m, __m512d, _mm512_mask_cvt_roundph_pd(IN(__m512d, c), M8, A128H, SAE))
HOP(ss, __m128, _mm_cvtsh_ss(IN(__m128, c), A128H))
HOP(ssm, __m128, _mm_mask_cvtsh_ss(IN(__m128, c), M8, IN(__m128, c), A128H))
HOP(ssz, __m128, _mm_maskz_cvt_roundsh_ss(M8, IN(__m128, c), A128H, SAE))
HOP(sd, __m128d, _mm_cvtsh_sd(IN(__m128d, c), A128H))
HOP(sdm, __m128d, _mm_mask_cvtsh_sd(IN(__m128d, c), M8, IN(__m128d, c), A128H))
HOP(sdz, __m128d, _mm_maskz_cvt_roundsh_sd(M8, IN(__m128d, c), A128H, SAE))
HOP(hsh, float, _mm_cvtsh_h(A128H) + 0.0f)

// ---- to half
#define PS128 IN(__m128, a)
#define PS256 IN(__m256, a)
#define PS512 IN(__m512, a)
#define PD128 IN(__m128d, a)
#define PD256 IN(__m256d, a)
#define PD512 IN(__m512d, a)
#define TOH(P, SRC128, SRC256, SRC512, R256, W128, M256, M512)                          \
  HOP(P##128, __m128h, _mm_cvt##W128##_ph(SRC128))                                      \
  HOP(P##128m, __m128h, _mm_mask_cvt##W128##_ph(IN(__m128h, c), M8, SRC128))            \
  HOP(P##128z, __m128h, _mm_maskz_cvt##W128##_ph(M8, SRC128))                           \
  HOP(P##256, R256, _mm256_cvt##W128##_ph(SRC256))                                      \
  HOP(P##256m, R256, _mm256_mask_cvt##W128##_ph(IN(R256, c), M256, SRC256))
TOH(hps, PS128, PS256, PS512, __m128h, xps, M8, M16)
TOH(hpd, PD128, PD256, PD512, __m128h, pd, M8, M8)
#define TOH512(P, R512, W, ROUND, SRC, MASK)                                            \
  HOP(P##512, R512, _mm512_cvt##W##_ph(SRC))                                            \
  HOP(P##512m, R512, _mm512_mask_cvt##W##_ph(IN(R512, c), MASK, SRC))                   \
  HOP(P##512r0, R512, _mm512_##ROUND##_ph(SRC, RN))                                     \
  HOP(P##512r1, R512, _mm512_##ROUND##_ph(SRC, RD))                                     \
  HOP(P##512r2, R512, _mm512_##ROUND##_ph(SRC, RU))                                     \
  HOP(P##512r3, R512, _mm512_##ROUND##_ph(SRC, RZ))                                     \
  HOP(P##512r4, R512, _mm512_##ROUND##_ph(SRC, CUR))
TOH512(hps, __m256h, xps, cvtx_roundps, PS512, M16)
TOH512(hpd, __m128h, pd, cvt_roundpd, PD512, M8)
HOP(hps512mr, __m256h, _mm512_mask_cvtx_roundps_ph(IN(__m256h, c), M16, PS512, RU))
HOP(hpd512zr, __m128h, _mm512_maskz_cvt_roundpd_ph(M8, PD512, RD))
#define SCALAR(P, T, W, SRC)                                                            \
  HOP(P##s, __m128h, _mm_cvt##W##_sh(IN(__m128h, c), SRC))                              \
  HOP(P##sm, __m128h, _mm_mask_cvt##W##_sh(IN(__m128h, c), M8, IN(__m128h, c), SRC))    \
  HOP(P##sz, __m128h, _mm_maskz_cvt##W##_sh(M8, IN(__m128h, c), SRC))                   \
  HOP(P##s0, __m128h, _mm_cvt_round##W##_sh(IN(__m128h, c), SRC, RN))                   \
  HOP(P##s1, __m128h, _mm_cvt_round##W##_sh(IN(__m128h, c), SRC, RD))                   \
  HOP(P##s2, __m128h, _mm_cvt_round##W##_sh(IN(__m128h, c), SRC, RU))                   \
  HOP(P##s3, __m128h, _mm_cvt_round##W##_sh(IN(__m128h, c), SRC, RZ))
SCALAR(hps, float, ss, PS128)
SCALAR(hpd, double, sd, PD128)

struct e { const char *n; hf f; int lanes; };
#define E(n, l) {#n, n, l},
static const struct e from_half[] = {
    E(ps128, 4) E(ps128m, 4) E(ps128z, 4) E(ps256, 8) E(ps256m, 8) E(ps512, 16) E(ps512m, 16) E(ps512z, 16)
    E(pd128, 2) E(pd128m, 2) E(pd256, 4) E(pd256z, 4) E(pd512, 8) E(pd512m, 8)
    E(ss, 1) E(ssm, 1) E(ssz, 1) E(sd, 1) E(sdm, 1) E(sdz, 1) E(hsh, 1)};
#define T(P, a, b, c) E(P##128, a) E(P##128m, a) E(P##128z, a) E(P##256, b) E(P##256m, b) E(P##512, c) \
  E(P##512m, c) E(P##512r0, c) E(P##512r1, c) E(P##512r2, c) E(P##512r3, c) E(P##512r4, c)          \
  E(P##s, 1) E(P##sm, 1) E(P##sz, 1) E(P##s0, 1) E(P##s1, 1) E(P##s2, 1) E(P##s3, 1)
static const struct e from_single[] = {T(hps, 4, 8, 16) E(hps512mr, 16)};
static const struct e from_double[] = {T(hpd, 2, 4, 8) E(hpd512zr, 8)};

// the value of a finite half; 0x7C00 stands for 65536, the next step beyond the largest
static double half_value(uint32_t h) {
  uint32_t e = (h >> 10) & 31, m = h & 0x3FF;
  union { uint64_t u; double d; } s;
  s.u = (uint64_t)((e ? e : 1) - 25 + 1023) << 52;
  return (double)(e ? m + 1024 : m) * s.d;
}
#define NPAIR (0x7C00u * 2 * 4)
#define NSRC (NPAIR + 20000u)
static uint64_t source_at(uint32_t i, int w) {
  if (i < NPAIR) {
    uint32_t h = i / 8, k = i & 3;
    double lo = half_value(h), mid = (lo + half_value(h + 1)) * 0.5;
    uint64_t bits;
    if (w == 32) {
      union { float f; uint32_t u; } s;
      s.f = (float)(k ? mid : lo);
      bits = s.u + (k == 2) - (k == 3);
    } else {
      union { double d; uint64_t u; } s;
      s.d = k ? mid : lo;
      bits = s.u + (k == 2) - (k == 3);
    }
    return bits ^ ((uint64_t)((i >> 2) & 1) << (w - 1));
  }
  if (w == 32)
    return rnd_single();
  return rnd_double();
}

int main(void) {
  H a, c;
  for (unsigned k = 0; k < COUNTOF(from_half); k++)
    for (int m = 0; m < NCSR; m++) {
      const struct e *op = &from_half[k];
      uint64_t h = SEED;
      for (uint32_t x = 0, it = 0; x < 0x10000; x += op->lanes, it++) {
        for (int i = 0; i < 32; i++)
          a.h[i] = (uint16_t)(x + i);
        other(&c, it);
        h = call1(h, op->f, &a, &c, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", op->n, csr_name[m], (unsigned long long)h);
    }
  for (int w = 32; w <= 64; w += 32) {
    const struct e *t = w == 32 ? from_single : from_double;
    unsigned cnt = w == 32 ? COUNTOF(from_single) : COUNTOF(from_double);
    for (unsigned k = 0; k < cnt; k++)
      for (int m = 0; m < NCSR; m++) {
        uint64_t h = SEED;
        rng_state = 0x9E3779B97F4A7C15ull + 977 * (k + 1);
        int lanes = t[k].lanes;
        // under 512 bits one block in eight of the neighbouring pairs
        for (uint32_t x = 0, it = 0; x < NSRC; x += lanes, it++) {
          if (lanes < 8 && x < NPAIR && (it & 7) != 0 && (x & 0x3FF8) != 0)
            continue;
          for (int i = 0; i < lanes; i++) {
            uint64_t v = source_at(x + i, w);
            if (w == 32) a.d[i] = (uint32_t)v; else a.q[i] = v;
          }
          other(&c, it);
          h = call1(h, t[k].f, &a, &c, mask_of(it), m);
        }
        printf("%s-%s %016llx\n", t[k].n, csr_name[m], (unsigned long long)h);
      }
  }
  return 0;
}
