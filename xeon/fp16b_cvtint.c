// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: conversions between half and 16, 32 and 64-bit integers. Every half value
// goes through every conversion to an integer; 16-bit integers to half are exhaustive; the 32
// and 64-bit sources cover every integer to 70000, both signs, and the neighbourhoods of the
// powers of two. Built with SCALAR64: the scalar forms with a 64-bit integer. Seven MXCSR modes; static rounding runs under all of them.
#include "fp16b_common.h"

#define A128H IN(__m128h, a)
#define A256H IN(__m256h, a)
#define A512H IN(__m512h, a)
#define M8 (__mmask8)m
#define M16 (__mmask16)m
#define M32 (__mmask32)m
#define SI128 IN(__m128i, c)
#define SI256 IN(__m256i, c)
#define SI512 IN(__m512i, c)

// ---- half to integer
// T: epi16/epu16/epi32/epu32/epi64/epu64; K: cvt or cvtt
#define P2I(K, T, A, M5, M6, M7)                                                        \
  HOP(K##_128_##T, __m128i, _mm_##K##ph_##T(A128H))                                  \
  HOP(K##_128m_##T, __m128i, _mm_mask_##K##ph_##T(SI128, M8, A128H))                 \
  HOP(K##_128z_##T, __m128i, _mm_maskz_##K##ph_##T(M8, A128H))                       \
  HOP(K##_256_##T, __m256i, _mm256_##K##ph_##T(A))                               \
  HOP(K##_256m_##T, __m256i, _mm256_mask_##K##ph_##T(SI256, M6, A))              \
  HOP(K##_512_##T, __m512i, _mm512_##K##ph_##T(M5))                                  \
  HOP(K##_512m_##T, __m512i, _mm512_mask_##K##ph_##T(SI512, M7, M5))                 \
  HOP(K##_512z_##T, __m512i, _mm512_maskz_##K##ph_##T(M7, M5))
P2I(cvt, epi16, A256H, A512H, M16, M32) P2I(cvtt, epi16, A256H, A512H, M16, M32)
P2I(cvt, epu16, A256H, A512H, M16, M32) P2I(cvtt, epu16, A256H, A512H, M16, M32)
P2I(cvt, epi32, A128H, A256H, M8, M16) P2I(cvtt, epi32, A128H, A256H, M8, M16)
P2I(cvt, epu32, A128H, A256H, M8, M16) P2I(cvtt, epu32, A128H, A256H, M8, M16)
P2I(cvt, epi64, A128H, A128H, M8, M8) P2I(cvtt, epi64, A128H, A128H, M8, M8)
P2I(cvt, epu64, A128H, A128H, M8, M8) P2I(cvtt, epu64, A128H, A128H, M8, M8)

#define RN (_MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC)
#define RD (_MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC)
#define RU (_MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC)
#define RZ (_MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC)
#define P2IR(T, ARG, M7)                                                             \
  HOP(r0_##T, __m512i, _mm512_cvt_roundph_##T(ARG, RN))                              \
  HOP(r1_##T, __m512i, _mm512_cvt_roundph_##T(ARG, RD))                              \
  HOP(r2_##T, __m512i, _mm512_mask_cvt_roundph_##T(SI512, M7, ARG, RU))              \
  HOP(r3_##T, __m512i, _mm512_maskz_cvt_roundph_##T(M7, ARG, RZ))                    \
  HOP(r4_##T, __m512i, _mm512_cvt_roundph_##T(ARG, _MM_FROUND_CUR_DIRECTION))        \
  HOP(rt_##T, __m512i, _mm512_cvtt_roundph_##T(ARG, _MM_FROUND_NO_EXC))               \
  HOP(r2u_##T, __m512i, _mm512_cvt_roundph_##T(ARG, RU))                              \
  HOP(r3u_##T, __m512i, _mm512_cvt_roundph_##T(ARG, RZ))
P2IR(epi16, A512H, M32) P2IR(epu16, A512H, M32) P2IR(epi32, A256H, M16)
P2IR(epu32, A256H, M16) P2IR(epi64, A128H, M8) P2IR(epu64, A128H, M8)

// scalar
#define SC(T, TY)                                                                    \
  HOP(sc_##T, TY, (TY)_mm_cvtsh_##T(A128H))                                          \
  HOP(sct_##T, TY, (TY)_mm_cvttsh_##T(A128H))                                        \
  HOP(sc0_##T, TY, (TY)_mm_cvt_roundsh_##T(A128H, RN))                               \
  HOP(sc1_##T, TY, (TY)_mm_cvt_roundsh_##T(A128H, RD))                               \
  HOP(sc2_##T, TY, (TY)_mm_cvt_roundsh_##T(A128H, RU))                               \
  HOP(sc3_##T, TY, (TY)_mm_cvt_roundsh_##T(A128H, RZ))                               \
  HOP(sct8_##T, TY, (TY)_mm_cvtt_roundsh_##T(A128H, _MM_FROUND_NO_EXC))
SC(i32, uint32_t) SC(u32, uint32_t)
#ifdef SCALAR64
SC(i64, uint64_t) SC(u64, uint64_t)
#endif

struct e { const char *n; hf f; int lanes; };
#define E(n, l) {#n, n, l},
#define E8(K, T, a, b, c) E(K##_128_##T, a) E(K##_128m_##T, a) E(K##_128z_##T, a) E(K##_256_##T, b) \
  E(K##_256m_##T, b) E(K##_512_##T, c) E(K##_512m_##T, c) E(K##_512z_##T, c)
#define ER(T, l) E(r0_##T, l) E(r1_##T, l) E(r2_##T, l) E(r3_##T, l) E(r4_##T, l) E(rt_##T, l) E(r2u_##T, l) E(r3u_##T, l)
#define ES(T) E(sc_##T, 1) E(sct_##T, 1) E(sc0_##T, 1) E(sc1_##T, 1) E(sc2_##T, 1) E(sc3_##T, 1) E(sct8_##T, 1)
static const struct e from_half[] = {
#ifndef SCALAR64
    E8(cvt, epi16, 8, 16, 32) E8(cvtt, epi16, 8, 16, 32) E8(cvt, epu16, 8, 16, 32) E8(cvtt, epu16, 8, 16, 32)
    E8(cvt, epi32, 4, 8, 16) E8(cvtt, epi32, 4, 8, 16) E8(cvt, epu32, 4, 8, 16) E8(cvtt, epu32, 4, 8, 16)
    E8(cvt, epi64, 2, 4, 8) E8(cvtt, epi64, 2, 4, 8) E8(cvt, epu64, 2, 4, 8) E8(cvtt, epu64, 2, 4, 8)
    ER(epi16, 32) ER(epu16, 32) ER(epi32, 16) ER(epu32, 16) ER(epi64, 8) ER(epu64, 8)
#endif
#ifdef SCALAR64
    ES(i64) ES(u64)
#else
    ES(i32) ES(u32)
#endif
};

// ---- integer to half. The merge source c is read as half.
#define SH128 IN(__m128h, c)
#define SH256 IN(__m256h, c)
#define SH512 IN(__m512h, c)
#define XI IN(__m128i, a)
#define YI IN(__m256i, a)
#define ZI IN(__m512i, a)
#define I2P(T, M1, M2, M3)                                                           \
  HOP(h128_##T, __m128h, _mm_cvt##T##_ph(XI))                                        \
  HOP(h128m_##T, __m128h, _mm_mask_cvt##T##_ph(SH128, M1, XI))                       \
  HOP(h128z_##T, __m128h, _mm_maskz_cvt##T##_ph(M1, XI))                             \
  HOP(h512_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt##T##_ph(ZI))          \
  HOP(h512m_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_mask_cvt##T##_ph(IN(__typeof__(_mm512_cvt##T##_ph(ZI)), c), M3, ZI)) \
  HOP(h256_##T, __typeof__(_mm256_cvt##T##_ph(YI)), _mm256_cvt##T##_ph(YI))          \
  HOP(h256m_##T, __typeof__(_mm256_cvt##T##_ph(YI)), _mm256_mask_cvt##T##_ph(IN(__typeof__(_mm256_cvt##T##_ph(YI)), c), M2, YI)) \
  HOP(h512r0_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt_round##T##_ph(ZI, RN)) \
  HOP(h512r1_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt_round##T##_ph(ZI, RD)) \
  HOP(h512r2_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_mask_cvt_round##T##_ph(IN(__typeof__(_mm512_cvt##T##_ph(ZI)), c), M3, ZI, RU)) \
  HOP(h512r3_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_maskz_cvt_round##T##_ph(M3, ZI, RZ)) \
  HOP(h512r4_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt_round##T##_ph(ZI, _MM_FROUND_CUR_DIRECTION)) \
  HOP(h512r2u_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt_round##T##_ph(ZI, RU)) \
  HOP(h512r3u_##T, __typeof__(_mm512_cvt##T##_ph(ZI)), _mm512_cvt_round##T##_ph(ZI, RZ))
I2P(epi16, M8, M16, M32) I2P(epu16, M8, M16, M32) I2P(epi32, M8, M8, M16)
I2P(epu32, M8, M8, M16) I2P(epi64, M8, M8, M8) I2P(epu64, M8, M8, M8)

#define SI32 (*(const volatile int32_t *)a)
#define SI64 (*(const volatile int64_t *)a)
#define S2P(N, X)                                                                    \
  HOP(s_##N, __m128h, _mm_cvt##N##_sh(SH128, X))                                     \
  HOP(s0_##N, __m128h, _mm_cvt_round##N##_sh(SH128, X, RN))                          \
  HOP(s1_##N, __m128h, _mm_cvt_round##N##_sh(SH128, X, RD))                          \
  HOP(s2_##N, __m128h, _mm_cvt_round##N##_sh(SH128, X, RU))                          \
  HOP(s3_##N, __m128h, _mm_cvt_round##N##_sh(SH128, X, RZ))
S2P(i32, SI32) S2P(u32, (unsigned)SI32)
#ifdef SCALAR64
S2P(i64, SI64) S2P(u64, (unsigned long long)SI64)
#endif

#define EI(T, a, b, c) E(h128_##T, a) E(h128m_##T, a) E(h128z_##T, a) E(h256_##T, b) E(h256m_##T, b) \
  E(h512_##T, c) E(h512m_##T, c) E(h512r0_##T, c) E(h512r1_##T, c) E(h512r2_##T, c) E(h512r3_##T, c) E(h512r4_##T, c) E(h512r2u_##T, c) E(h512r3u_##T, c)
#define EJ(N) E(s_##N, 1) E(s0_##N, 1) E(s1_##N, 1) E(s2_##N, 1) E(s3_##N, 1)
#ifdef SCALAR64
static const struct e from16[] = {{0, 0, 0}};
static const struct e from32[] = {{0, 0, 0}};
static const struct e from64[] = {EJ(i64) EJ(u64)};
#define N16 0
#define N32 0
#else
static const struct e from16[] = {EI(epi16, 8, 16, 32) EI(epu16, 8, 16, 32)};
static const struct e from32[] = {EI(epi32, 4, 8, 16) EI(epu32, 4, 8, 16) EJ(i32) EJ(u32)};
static const struct e from64[] = {EI(epi64, 2, 4, 8) EI(epu64, 2, 4, 8)};
#define N16 COUNTOF(from16)
#define N32 COUNTOF(from32)
#endif

// the i-th 32 and 64-bit source
#define NINT (140002u + 64 * 2 * 9 + 6000u)
static uint64_t int_at(uint32_t i, int w) {
  if (i < 140002u) { // every integer to +-70000
    int64_t v = (int64_t)(i >> 1);
    return (uint64_t)((i & 1) ? -v : v);
  }
  i -= 140002u;
  if (i < 64 * 2 * 9) { // around +-2^k, and 2^k plus small values (truncation traps)
    static const int64_t d[9] = {-2, -1, 0, 1, 2, 16, 65519, 65520, -65520};
    uint64_t v = (1ull << ((i / 18) % (w == 64 ? 64 : 32))) + (uint64_t)d[i % 9];
    return (i / 9) & 1 ? 0 - v : v;
  }
  return rnd_int();
}

int main(void) {
  H a, c;
  // half to integer: all 65536 inputs, in every MXCSR mode
  for (unsigned k = 0; k < COUNTOF(from_half); k++)
    for (int m = 0; m < NCSR; m++) {
      const struct e *op = &from_half[k];
      // every form sees all 65536 values in every mode
      uint32_t step = op->lanes;
      uint64_t h = SEED;
      for (uint32_t x = 0, it = 0; x < 0x10000; x += step, it++) {
        for (int i = 0; i < 32; i++)
          a.h[i] = (uint16_t)(x + i);
        other(&c, it);
        h = call1(h, op->f, &a, &c, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", op->n, csr_name[m], (unsigned long long)h);
    }
  // 16-bit integers to half: all 65536
  for (unsigned k = 0; k < N16; k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      for (uint32_t x = 0, it = 0; x < 0x10000; x += from16[k].lanes, it++) {
        for (int i = 0; i < 32; i++)
          a.h[i] = (uint16_t)(x + i);
        other(&c, it);
        h = call1(h, from16[k].f, &a, &c, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", from16[k].n, csr_name[m], (unsigned long long)h);
    }
  for (int w = 32; w <= 64; w += 32) {
    const struct e *t = w == 32 ? from32 : from64;
    unsigned cnt = w == 32 ? N32 : COUNTOF(from64);
    for (unsigned k = 0; k < cnt; k++)
      for (int m = 0; m < NCSR; m++) {
        uint64_t h = SEED;
        rng_state = 0x9E3779B97F4A7C15ull + 977 * (k + 1);
        int lanes = t[k].lanes;
        // forms under 512 bits: every value only for one integer in eight beyond the first 2^13
        for (uint32_t x = 0, it = 0; x < NINT; x += lanes, it++) {
          if (lanes < 8 && x > 8192 && x < 130000 && (it & 7))
            continue;
          for (int i = 0; i < lanes; i++) {
            uint64_t v = int_at(x + i, w);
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
