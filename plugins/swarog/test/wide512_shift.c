// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX-512 shifts by the count in an xmm register and by a vector of counts, at
// every width that needs AVX-512. Counts include 0, width-1, width, width+1 and
// values with only high bits set; an xmm count has garbage in its upper qword.
#include "wide512_common.h"

#define BYXMM(name, T, F)                                                               \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(__m128i, c, pb); (void)pc; (void)k;                            \
    T r = F(a, c); STORE(r);                                                            \
  }
BYXMM(sll_w512, __m512i, _mm512_sll_epi16)
BYXMM(sll_d512, __m512i, _mm512_sll_epi32)
BYXMM(sll_q512, __m512i, _mm512_sll_epi64)
BYXMM(srl_w512, __m512i, _mm512_srl_epi16)
BYXMM(srl_d512, __m512i, _mm512_srl_epi32)
BYXMM(srl_q512, __m512i, _mm512_srl_epi64)
BYXMM(sra_w512, __m512i, _mm512_sra_epi16)
BYXMM(sra_d512, __m512i, _mm512_sra_epi32)
BYXMM(sra_q512, __m512i, _mm512_sra_epi64)
BYXMM(sra_q128, __m128i, _mm_sra_epi64)
BYXMM(sra_q256, __m256i, _mm256_sra_epi64)

#define BYVEC(name, T, F)                                                               \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(T, c, pb); (void)pc; (void)k;                                  \
    T r = F(a, c); STORE(r);                                                            \
  }
BYVEC(sllv_w128, __m128i, _mm_sllv_epi16)
BYVEC(sllv_w256, __m256i, _mm256_sllv_epi16)
BYVEC(sllv_w512, __m512i, _mm512_sllv_epi16)
BYVEC(srlv_w128, __m128i, _mm_srlv_epi16)
BYVEC(srlv_w256, __m256i, _mm256_srlv_epi16)
BYVEC(srlv_w512, __m512i, _mm512_srlv_epi16)
BYVEC(srav_w128, __m128i, _mm_srav_epi16)
BYVEC(srav_w256, __m256i, _mm256_srav_epi16)
BYVEC(srav_w512, __m512i, _mm512_srav_epi16)
BYVEC(sllv_d512, __m512i, _mm512_sllv_epi32)
BYVEC(srlv_d512, __m512i, _mm512_srlv_epi32)
BYVEC(srav_d512, __m512i, _mm512_srav_epi32)
BYVEC(sllv_q512, __m512i, _mm512_sllv_epi64)
BYVEC(srlv_q512, __m512i, _mm512_srlv_epi64)
BYVEC(srav_q128, __m128i, _mm_srav_epi64)
BYVEC(srav_q256, __m256i, _mm256_srav_epi64)
BYVEC(srav_q512, __m512i, _mm512_srav_epi64)

#define E(n, w) {{#n, n}, w}
static const struct { struct op op; int w; } XMM[] = {
    E(sll_w512, 2), E(sll_d512, 4), E(sll_q512, 8), E(srl_w512, 2), E(srl_d512, 4), E(srl_q512, 8),
    E(sra_w512, 2), E(sra_d512, 4), E(sra_q512, 8), E(sra_q128, 8), E(sra_q256, 8)},
  VEC[] = {
    E(sllv_w128, 2), E(sllv_w256, 2), E(sllv_w512, 2), E(srlv_w128, 2), E(srlv_w256, 2), E(srlv_w512, 2),
    E(srav_w128, 2), E(srav_w256, 2), E(srav_w512, 2), E(sllv_d512, 4), E(srlv_d512, 4), E(srav_d512, 4),
    E(sllv_q512, 8), E(srlv_q512, 8), E(srav_q128, 8), E(srav_q256, 8), E(srav_q512, 8)};

static uint64_t count(int bits) {
  const uint64_t c[] = {0, 1, 2, (uint64_t)bits / 2, (uint64_t)bits - 1, (uint64_t)bits, (uint64_t)bits + 1,
                        2 * (uint64_t)bits - 1, 255, 256, 0x80000000u, 0x100000000ull,
                        0x8000000000000000ull, 0xffffffffffffffffull, 0x100000001ull};
  return rnd() % 2 ? rnd() % bits : c[rnd() % (sizeof c / sizeof c[0])];
}

int main(void) {
  for (unsigned t = 0; t < sizeof XMM / sizeof XMM[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < 4000; it++) {
      uint8_t a[64], b[64], o[64] = {0};
      fill_mix(a);
      fill_random(b);
      uint64_t c = count(XMM[t].w * 8);
      memcpy(b, &c, 8);
      XMM[t].op.fn(a, b, 0, 0, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", XMM[t].op.name, (unsigned long long)h);
  }
  for (unsigned t = 0; t < sizeof VEC / sizeof VEC[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < 4000; it++) {
      uint8_t a[64], b[64] = {0}, o[64] = {0};
      fill_mix(a);
      for (int i = 0; i < 64; i += VEC[t].w) {
        uint64_t c = count(VEC[t].w * 8);
        memcpy(b + i, &c, VEC[t].w);
      }
      VEC[t].op.fn(a, b, 0, 0, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", VEC[t].op.name, (unsigned long long)h);
  }
  return 0;
}
