// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Variable shuffles of 16, 32 and 64-bit elements (permvar, vpermi2var,
// vpermilvar), with every index value in every position and garbage in the
// ignored index bits, and compress and expand with every mask of up to 16 bits.
#include "wide512_common.h"

// pa: first table, pb: indices, pc: second table
#define PERM1(name, T, TI, F)                                                           \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(TI, i, pb); (void)pc; (void)k;                                 \
    T r = F(i, a); STORE(r);                                                            \
  }
PERM1(permw128, __m128i, __m128i, _mm_permutexvar_epi16)
PERM1(permw256, __m256i, __m256i, _mm256_permutexvar_epi16)
PERM1(permw512, __m512i, __m512i, _mm512_permutexvar_epi16)
PERM1(permd512, __m512i, __m512i, _mm512_permutexvar_epi32)
PERM1(permps512, __m512, __m512i, _mm512_permutexvar_ps)
PERM1(permq256, __m256i, __m256i, _mm256_permutexvar_epi64)
PERM1(permpd256, __m256d, __m256i, _mm256_permutexvar_pd)
PERM1(permq512, __m512i, __m512i, _mm512_permutexvar_epi64)
PERM1(permpd512, __m512d, __m512i, _mm512_permutexvar_pd)

#define PERM2(name, T, TI, F)                                                           \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(TI, i, pb); LOAD(T, b, pc); (void)k;                           \
    T r = F(a, i, b); STORE(r);                                                         \
  }
PERM2(perm2w128, __m128i, __m128i, _mm_permutex2var_epi16)
PERM2(perm2w256, __m256i, __m256i, _mm256_permutex2var_epi16)
PERM2(perm2w512, __m512i, __m512i, _mm512_permutex2var_epi16)
PERM2(perm2d128, __m128i, __m128i, _mm_permutex2var_epi32)
PERM2(perm2d256, __m256i, __m256i, _mm256_permutex2var_epi32)
PERM2(perm2d512, __m512i, __m512i, _mm512_permutex2var_epi32)
PERM2(perm2q128, __m128i, __m128i, _mm_permutex2var_epi64)
PERM2(perm2q256, __m256i, __m256i, _mm256_permutex2var_epi64)
PERM2(perm2q512, __m512i, __m512i, _mm512_permutex2var_epi64)
PERM2(perm2ps128, __m128, __m128i, _mm_permutex2var_ps)
PERM2(perm2ps256, __m256, __m256i, _mm256_permutex2var_ps)
PERM2(perm2ps512, __m512, __m512i, _mm512_permutex2var_ps)
PERM2(perm2pd128, __m128d, __m128i, _mm_permutex2var_pd)
PERM2(perm2pd256, __m256d, __m256i, _mm256_permutex2var_pd)
PERM2(perm2pd512, __m512d, __m512i, _mm512_permutex2var_pd)

OP(permilps512) {
  LOAD(__m512, a, pa); LOAD(__m512i, i, pb); (void)pc; (void)k;
  __m512 r = _mm512_permutevar_ps(a, i); STORE(r);
}
OP(permilpd512) {
  LOAD(__m512d, a, pa); LOAD(__m512i, i, pb); (void)pc; (void)k;
  __m512d r = _mm512_permutevar_pd(a, i); STORE(r);
}
// constant indices
OP(permd_const) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m512i r = _mm512_permutexvar_epi32(
      _mm512_set_epi32(0, 15, 1, 14, 2, 13, 3, 12, 19, 20, -1, 7, 7, 8, 100, 5), a);
  STORE(r);
}
OP(perm2q_const) {
  LOAD(__m512i, a, pa); LOAD(__m512i, b, pc); (void)pb; (void)k;
  __m512i r = _mm512_permutex2var_epi64(a, _mm512_set_epi64(0, 15, 8, 7, -1, 17, 4, 12), b);
  STORE(r);
}

// pa: source, pc: passthru, k: mask
#define CE(name, T, M, F, Z)                                                            \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(T, p, pc); (void)pb;                                           \
    T r = F(p, (M)k, a); STORE(r);                                                      \
  }                                                                                     \
  OP(name##_z) {                                                                        \
    LOAD(T, a, pa); (void)pb; (void)pc;                                                 \
    T r = Z((M)k, a); STORE(r);                                                         \
  }
#define CE_ALL(SHAPE, T, M, SUF)                                                        \
  CE(compress_##SHAPE, T, M, SUF##_mask_compress_##SHAPE, SUF##_maskz_compress_##SHAPE) \
  CE(expand_##SHAPE, T, M, SUF##_mask_expand_##SHAPE, SUF##_maskz_expand_##SHAPE)
#define ce_d128(n, F, Z) CE(n, __m128i, __mmask8, F, Z)
ce_d128(compress_d128, _mm_mask_compress_epi32, _mm_maskz_compress_epi32)
ce_d128(expand_d128, _mm_mask_expand_epi32, _mm_maskz_expand_epi32)
CE(compress_d256, __m256i, __mmask8, _mm256_mask_compress_epi32, _mm256_maskz_compress_epi32)
CE(expand_d256, __m256i, __mmask8, _mm256_mask_expand_epi32, _mm256_maskz_expand_epi32)
CE(compress_d512, __m512i, __mmask16, _mm512_mask_compress_epi32, _mm512_maskz_compress_epi32)
CE(expand_d512, __m512i, __mmask16, _mm512_mask_expand_epi32, _mm512_maskz_expand_epi32)
CE(compress_q128, __m128i, __mmask8, _mm_mask_compress_epi64, _mm_maskz_compress_epi64)
CE(expand_q128, __m128i, __mmask8, _mm_mask_expand_epi64, _mm_maskz_expand_epi64)
CE(compress_q256, __m256i, __mmask8, _mm256_mask_compress_epi64, _mm256_maskz_compress_epi64)
CE(expand_q256, __m256i, __mmask8, _mm256_mask_expand_epi64, _mm256_maskz_expand_epi64)
CE(compress_q512, __m512i, __mmask8, _mm512_mask_compress_epi64, _mm512_maskz_compress_epi64)
CE(expand_q512, __m512i, __mmask8, _mm512_mask_expand_epi64, _mm512_maskz_expand_epi64)
CE(compress_ps128, __m128, __mmask8, _mm_mask_compress_ps, _mm_maskz_compress_ps)
CE(expand_ps128, __m128, __mmask8, _mm_mask_expand_ps, _mm_maskz_expand_ps)
CE(compress_ps256, __m256, __mmask8, _mm256_mask_compress_ps, _mm256_maskz_compress_ps)
CE(expand_ps256, __m256, __mmask8, _mm256_mask_expand_ps, _mm256_maskz_expand_ps)
CE(compress_ps512, __m512, __mmask16, _mm512_mask_compress_ps, _mm512_maskz_compress_ps)
CE(expand_ps512, __m512, __mmask16, _mm512_mask_expand_ps, _mm512_maskz_expand_ps)
CE(compress_pd128, __m128d, __mmask8, _mm_mask_compress_pd, _mm_maskz_compress_pd)
CE(expand_pd128, __m128d, __mmask8, _mm_mask_expand_pd, _mm_maskz_expand_pd)
CE(compress_pd256, __m256d, __mmask8, _mm256_mask_compress_pd, _mm256_maskz_compress_pd)
CE(expand_pd256, __m256d, __mmask8, _mm256_mask_expand_pd, _mm256_maskz_expand_pd)
CE(compress_pd512, __m512d, __mmask8, _mm512_mask_compress_pd, _mm512_maskz_compress_pd)
CE(expand_pd512, __m512d, __mmask8, _mm512_mask_expand_pd, _mm512_maskz_expand_pd)

#define P(n, w, t) {{#n, n}, w, t}
static const struct { struct op op; int w, t; } PERMS[] = { // element bytes, table elements
    P(permw128, 2, 8), P(permw256, 2, 16), P(permw512, 2, 32), P(permd512, 4, 16), P(permps512, 4, 16),
    P(permq256, 8, 4), P(permpd256, 8, 4), P(permq512, 8, 8), P(permpd512, 8, 8),
    P(perm2w128, 2, 16), P(perm2w256, 2, 32), P(perm2w512, 2, 64), P(perm2d128, 4, 8), P(perm2d256, 4, 16),
    P(perm2d512, 4, 32), P(perm2q128, 8, 4), P(perm2q256, 8, 8), P(perm2q512, 8, 16), P(perm2ps128, 4, 8),
    P(perm2ps256, 4, 16), P(perm2ps512, 4, 32), P(perm2pd128, 8, 4), P(perm2pd256, 8, 8), P(perm2pd512, 8, 16),
    P(permilps512, 4, 4), P(permilpd512, 8, 4), P(permd_const, 4, 16), P(perm2q_const, 8, 16)};
#define C(n, bits) {{#n, n}, bits}, {{#n "_z", n##_z}, bits}
static const struct { struct op op; int n; } CES[] = {
    C(compress_d128, 4), C(expand_d128, 4), C(compress_d256, 8), C(expand_d256, 8), C(compress_d512, 16),
    C(expand_d512, 16), C(compress_q128, 2), C(expand_q128, 2), C(compress_q256, 4), C(expand_q256, 4),
    C(compress_q512, 8), C(expand_q512, 8), C(compress_ps128, 4), C(expand_ps128, 4), C(compress_ps256, 8),
    C(expand_ps256, 8), C(compress_ps512, 16), C(expand_ps512, 16), C(compress_pd128, 2), C(expand_pd128, 2),
    C(compress_pd256, 4), C(expand_pd256, 4), C(compress_pd512, 8), C(expand_pd512, 8)};

int main(void) {
  for (unsigned t = 0; t < sizeof PERMS / sizeof PERMS[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    int w = PERMS[t].w, T = PERMS[t].t;
    for (int it = 0; it < 640; it++) {
      uint8_t a[64], b[64], c[64], o[64] = {0};
      fill_random(a);
      fill_random(c);
      fill_random(b);
      if (it % 5) // element j takes index it + j (mod 2T), the other bits are random
        for (int j = 0; j * w < 64; j++) {
          uint64_t x = rnd();
          x = (x & ~(uint64_t)(2 * T - 1)) | ((it + j) & (2 * T - 1));
          if (it % 5 == 1)
            x &= (uint64_t)(T - 1);
          memcpy(b + j * w, &x, w);
        }
      PERMS[t].op.fn(a, b, c, 0, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", PERMS[t].op.name, (unsigned long long)h);
  }
  for (unsigned t = 0; t < sizeof CES / sizeof CES[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    int n = CES[t].n;
    uint8_t a[64], c[64];
    for (uint32_t m = 0; m < (n == 16 ? 65536u : 256u * 4); m++) {
      if (m % (n == 16 ? 256 : 1) == 0) {
        fill_random(a);
        fill_random(c);
      }
      uint8_t o[64] = {0};
      // every mask of n bits, with garbage above them
      uint64_t k = n == 16 ? m : (m & ((1u << n) - 1)) | ((m >> 8) ? rnd() << n : 0);
      CES[t].op.fn(a, 0, c, k, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", CES[t].op.name, (unsigned long long)h);
  }
  return 0;
}
