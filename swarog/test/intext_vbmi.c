// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX512-VBMI (vpermb, vpermi2b / vpermt2b, vpmultishiftqb), BITALG (vpshufbitqmb) in all widths, plain and masked, with variable and constant control vectors.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

static const V512 CI = {{0x80402010u, 0x3f40413fu, 0x00010203u, 0xfffefdfcu, 0x0f1f2f3fu, 0x7f7e7d7cu, 0x11223344u, 0xc0a08060u,
                         0x04040404u, 0x20212223u, 0x3b3a3938u, 0x08101820u, 0x00000000u, 0xffffffffu, 0x01030507u, 0x5a5aa5a5u}};
NI static __m128i pb128(__m128i i, __m128i a) { return _mm_permutexvar_epi8(i, a); }
NI static __m128i pbm128(__m128i s, uint64_t k, __m128i i, __m128i a) { return _mm_mask_permutexvar_epi8(s, (__mmask16)k, i, a); }
NI static __m128i pbc128(__m128i a) { return _mm_permutexvar_epi8(LD128(CI,0), a); }
NI static __m128i p2128(__m128i a, __m128i i, __m128i b) { return _mm_permutex2var_epi8(a, i, b); }
NI static __m128i p2m128(__m128i a, uint64_t k, __m128i i, __m128i b) { return _mm_mask_permutex2var_epi8(a, (__mmask16)k, i, b); }
NI static __m128i p2i128(__m128i a, __m128i i, uint64_t k, __m128i b) { return _mm_mask2_permutex2var_epi8(a, i, (__mmask16)k, b); }
NI static __m128i p2z128(uint64_t k, __m128i a, __m128i i, __m128i b) { return _mm_maskz_permutex2var_epi8((__mmask16)k, a, i, b); }
NI static __m128i p2c128(__m128i a, __m128i b) { return _mm_permutex2var_epi8(a, LD128(CI,0), b); }
NI static __m128i ms128(__m128i c, __m128i d) { return _mm_multishift_epi64_epi8(c, d); }
NI static __m128i msm128(__m128i s, uint64_t k, __m128i c, __m128i d) { return _mm_mask_multishift_epi64_epi8(s, (__mmask16)k, c, d); }
NI static __m128i msc128(__m128i d) { return _mm_multishift_epi64_epi8(LD128(CI,0), d); }
NI static uint64_t sq128(__m128i d, __m128i c) { return (uint64_t)_mm_bitshuffle_epi64_mask(d, c); }
NI static uint64_t sqm128(uint64_t k, __m128i d, __m128i c) { return (uint64_t)_mm_mask_bitshuffle_epi64_mask((__mmask16)k, d, c); }
static void t128(void) {
  uint64_t h[13];
  for (int j = 0; j < 13; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m128i a = LD128(x,0), b = LD128(y,0), c = LD128(z,0);
    uint64_t k = rnd();
    HASH(h[0], pb128(b, a)); HASH(h[1], pbm128(c, k, b, a)); HASH(h[2], pbc128(a)); HASH(h[3], p2128(a, b, c)); HASH(h[4], p2m128(a, k, b, c)); HASH(h[5], p2i128(a, b, k, c)); HASH(h[6], p2z128(k, a, b, c)); HASH(h[7], p2c128(a, c)); HASH(h[8], ms128(b, a)); HASH(h[9], msm128(c, k, b, a)); HASH(h[10], msc128(a)); HASH(h[11], sq128(a, b)); HASH(h[12], sqm128(k, a, b));
  }
  put("permb128", h[0]);
  put("mask_permb128", h[1]);
  put("const_permb128", h[2]);
  put("permi2b128", h[3]);
  put("mask_permt2b128", h[4]);
  put("mask2_permi2b128", h[5]);
  put("maskz_permt2b128", h[6]);
  put("const_permi2b128", h[7]);
  put("multishift128", h[8]);
  put("mask_multishift128", h[9]);
  put("const_multishift128", h[10]);
  put("shufbitqmb128", h[11]);
  put("mask_shufbitqmb128", h[12]);
}
NI static __m256i pb256(__m256i i, __m256i a) { return _mm256_permutexvar_epi8(i, a); }
NI static __m256i pbm256(__m256i s, uint64_t k, __m256i i, __m256i a) { return _mm256_mask_permutexvar_epi8(s, (__mmask32)k, i, a); }
NI static __m256i pbc256(__m256i a) { return _mm256_permutexvar_epi8(LD256(CI,0), a); }
NI static __m256i p2256(__m256i a, __m256i i, __m256i b) { return _mm256_permutex2var_epi8(a, i, b); }
NI static __m256i p2m256(__m256i a, uint64_t k, __m256i i, __m256i b) { return _mm256_mask_permutex2var_epi8(a, (__mmask32)k, i, b); }
NI static __m256i p2i256(__m256i a, __m256i i, uint64_t k, __m256i b) { return _mm256_mask2_permutex2var_epi8(a, i, (__mmask32)k, b); }
NI static __m256i p2z256(uint64_t k, __m256i a, __m256i i, __m256i b) { return _mm256_maskz_permutex2var_epi8((__mmask32)k, a, i, b); }
NI static __m256i p2c256(__m256i a, __m256i b) { return _mm256_permutex2var_epi8(a, LD256(CI,0), b); }
NI static __m256i ms256(__m256i c, __m256i d) { return _mm256_multishift_epi64_epi8(c, d); }
NI static __m256i msm256(__m256i s, uint64_t k, __m256i c, __m256i d) { return _mm256_mask_multishift_epi64_epi8(s, (__mmask32)k, c, d); }
NI static __m256i msc256(__m256i d) { return _mm256_multishift_epi64_epi8(LD256(CI,0), d); }
NI static uint64_t sq256(__m256i d, __m256i c) { return (uint64_t)_mm256_bitshuffle_epi64_mask(d, c); }
NI static uint64_t sqm256(uint64_t k, __m256i d, __m256i c) { return (uint64_t)_mm256_mask_bitshuffle_epi64_mask((__mmask32)k, d, c); }
static void t256(void) {
  uint64_t h[13];
  for (int j = 0; j < 13; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i a = LD256(x,0), b = LD256(y,0), c = LD256(z,0);
    uint64_t k = rnd();
    HASH(h[0], pb256(b, a)); HASH(h[1], pbm256(c, k, b, a)); HASH(h[2], pbc256(a)); HASH(h[3], p2256(a, b, c)); HASH(h[4], p2m256(a, k, b, c)); HASH(h[5], p2i256(a, b, k, c)); HASH(h[6], p2z256(k, a, b, c)); HASH(h[7], p2c256(a, c)); HASH(h[8], ms256(b, a)); HASH(h[9], msm256(c, k, b, a)); HASH(h[10], msc256(a)); HASH(h[11], sq256(a, b)); HASH(h[12], sqm256(k, a, b));
  }
  put("permb256", h[0]);
  put("mask_permb256", h[1]);
  put("const_permb256", h[2]);
  put("permi2b256", h[3]);
  put("mask_permt2b256", h[4]);
  put("mask2_permi2b256", h[5]);
  put("maskz_permt2b256", h[6]);
  put("const_permi2b256", h[7]);
  put("multishift256", h[8]);
  put("mask_multishift256", h[9]);
  put("const_multishift256", h[10]);
  put("shufbitqmb256", h[11]);
  put("mask_shufbitqmb256", h[12]);
}
NI static __m512i pb512(__m512i i, __m512i a) { return _mm512_permutexvar_epi8(i, a); }
NI static __m512i pbm512(__m512i s, uint64_t k, __m512i i, __m512i a) { return _mm512_mask_permutexvar_epi8(s, (__mmask64)k, i, a); }
NI static __m512i pbc512(__m512i a) { return _mm512_permutexvar_epi8(LD512(CI), a); }
NI static __m512i p2512(__m512i a, __m512i i, __m512i b) { return _mm512_permutex2var_epi8(a, i, b); }
NI static __m512i p2m512(__m512i a, uint64_t k, __m512i i, __m512i b) { return _mm512_mask_permutex2var_epi8(a, (__mmask64)k, i, b); }
NI static __m512i p2i512(__m512i a, __m512i i, uint64_t k, __m512i b) { return _mm512_mask2_permutex2var_epi8(a, i, (__mmask64)k, b); }
NI static __m512i p2z512(uint64_t k, __m512i a, __m512i i, __m512i b) { return _mm512_maskz_permutex2var_epi8((__mmask64)k, a, i, b); }
NI static __m512i p2c512(__m512i a, __m512i b) { return _mm512_permutex2var_epi8(a, LD512(CI), b); }
NI static __m512i ms512(__m512i c, __m512i d) { return _mm512_multishift_epi64_epi8(c, d); }
NI static __m512i msm512(__m512i s, uint64_t k, __m512i c, __m512i d) { return _mm512_mask_multishift_epi64_epi8(s, (__mmask64)k, c, d); }
NI static __m512i msc512(__m512i d) { return _mm512_multishift_epi64_epi8(LD512(CI), d); }
NI static uint64_t sq512(__m512i d, __m512i c) { return (uint64_t)_mm512_bitshuffle_epi64_mask(d, c); }
NI static uint64_t sqm512(uint64_t k, __m512i d, __m512i c) { return (uint64_t)_mm512_mask_bitshuffle_epi64_mask((__mmask64)k, d, c); }
static void t512(void) {
  uint64_t h[13];
  for (int j = 0; j < 13; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m512i a = LD512(x), b = LD512(y), c = LD512(z);
    uint64_t k = rnd();
    HASH(h[0], pb512(b, a)); HASH(h[1], pbm512(c, k, b, a)); HASH(h[2], pbc512(a)); HASH(h[3], p2512(a, b, c)); HASH(h[4], p2m512(a, k, b, c)); HASH(h[5], p2i512(a, b, k, c)); HASH(h[6], p2z512(k, a, b, c)); HASH(h[7], p2c512(a, c)); HASH(h[8], ms512(b, a)); HASH(h[9], msm512(c, k, b, a)); HASH(h[10], msc512(a)); HASH(h[11], sq512(a, b)); HASH(h[12], sqm512(k, a, b));
  }
  put("permb512", h[0]);
  put("mask_permb512", h[1]);
  put("const_permb512", h[2]);
  put("permi2b512", h[3]);
  put("mask_permt2b512", h[4]);
  put("mask2_permi2b512", h[5]);
  put("maskz_permt2b512", h[6]);
  put("const_permi2b512", h[7]);
  put("multishift512", h[8]);
  put("mask_multishift512", h[9]);
  put("const_multishift512", h[10]);
  put("shufbitqmb512", h[11]);
  put("mask_shufbitqmb512", h[12]);
}
int main(void) {
  t128();
  t256();
  t512();
  return 0;
}
