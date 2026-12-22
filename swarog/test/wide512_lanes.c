// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The 512-bit operations that work per 128-bit lane (packs, pavg, pmaddubsw,
// pmaddwd, pmulh*, psadbw, pshufb), dbpsadbw with every immediate at every width,
// conflict detection, and the mask-register kadd and ktest.
#include "wide512_common.h"

#define BIN(name, F)                                                                    \
  OP(name) {                                                                            \
    LOAD(__m512i, a, pa); LOAD(__m512i, b, pb); (void)pc; (void)k;                      \
    __m512i r = F(a, b); STORE(r);                                                      \
  }
BIN(packsswb, _mm512_packs_epi16)
BIN(packssdw, _mm512_packs_epi32)
BIN(packuswb, _mm512_packus_epi16)
BIN(packusdw, _mm512_packus_epi32)
BIN(pavgb, _mm512_avg_epu8)
BIN(pavgw, _mm512_avg_epu16)
BIN(pmaddubsw, _mm512_maddubs_epi16)
BIN(pmaddwd, _mm512_madd_epi16)
BIN(pmulhrsw, _mm512_mulhrs_epi16)
BIN(pmulhw, _mm512_mulhi_epi16)
BIN(pmulhuw, _mm512_mulhi_epu16)
BIN(psadbw, _mm512_sad_epu8)
BIN(pshufb, _mm512_shuffle_epi8)

// constant shuffle control
OP(pshufb_const) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m512i r = _mm512_shuffle_epi8(a, _mm512_set_epi64(0x8001020304050607ll, 0x0f0e0d0c80808080ll, 0x0101010101010101ll,
                                                      0x1f1e1d1c1b1a1918ll, 0x0700060105020403ll, 0x8f7f6f5f4f3f2f1fll,
                                                      0x0000000000000000ll, 0x090a0b0c0d0e0f08ll));
  STORE(r);
}

#define CONFLICT(name, T, F)                                                            \
  OP(name) {                                                                            \
    LOAD(T, a, pa); (void)pb; (void)pc; (void)k;                                        \
    T r = F(a); STORE(r);                                                               \
  }
CONFLICT(conflict_d128, __m128i, _mm_conflict_epi32)
CONFLICT(conflict_d256, __m256i, _mm256_conflict_epi32)
CONFLICT(conflict_d512, __m512i, _mm512_conflict_epi32)
CONFLICT(conflict_q128, __m128i, _mm_conflict_epi64)
CONFLICT(conflict_q256, __m256i, _mm256_conflict_epi64)
CONFLICT(conflict_q512, __m512i, _mm512_conflict_epi64)

#define BCASTM(name, T, M, F)                                                            \
  OP(name) {                                                                            \
    (void)pa; (void)pb; (void)pc;                                                       \
    T r = F((M)k); STORE(r);                                                            \
  }
BCASTM(bcastmb128, __m128i, __mmask8, _mm_broadcastmb_epi64)
BCASTM(bcastmb256, __m256i, __mmask8, _mm256_broadcastmb_epi64)
BCASTM(bcastmb512, __m512i, __mmask8, _mm512_broadcastmb_epi64)
BCASTM(bcastmw128, __m128i, __mmask16, _mm_broadcastmw_epi32)
BCASTM(bcastmw256, __m256i, __mmask16, _mm256_broadcastmw_epi32)
BCASTM(bcastmw512, __m512i, __mmask16, _mm512_broadcastmw_epi32)

#define KADD(name, T, F)                                                                \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(T, b, pb); (void)pc; (void)k;                                  \
    T r = F(a, b); STORE(r);                                                            \
  }
KADD(kadd8, __mmask8, _kadd_mask8)
KADD(kadd16, __mmask16, _kadd_mask16)
KADD(kadd32, __mmask32, _kadd_mask32)
KADD(kadd64, __mmask64, _kadd_mask64)
// The first operand is derived from k so that both results occur often: a = 0,
// a = b, a = ~b and unrelated values.
#define KTEST(name, T, F)                                                               \
  OP(name) {                                                                            \
    LOAD(T, b, pb); LOAD(T, x, pa); (void)pc;                                           \
    T a = (k & 3) == 0 ? x : (k & 3) == 1 ? (T)(b | x) : (k & 3) == 2 ? (T)(~b & x) : (T)0; \
    unsigned char r = F(a, b); STORE(r);                                                \
  }
KTEST(ktestz8, __mmask8, _ktestz_mask8_u8)
KTEST(ktestc8, __mmask8, _ktestc_mask8_u8)
KTEST(ktestz16, __mmask16, _ktestz_mask16_u8)
KTEST(ktestc16, __mmask16, _ktestc_mask16_u8)
KTEST(ktestz32, __mmask32, _ktestz_mask32_u8)
KTEST(ktestc32, __mmask32, _ktestc_mask32_u8)
KTEST(ktestz64, __mmask64, _ktestz_mask64_u8)
KTEST(ktestc64, __mmask64, _ktestc_mask64_u8)

#define P1(i) case i: r = F(a, b, i); break;
#define P4(i) P1(i) P1(i + 1) P1(i + 2) P1(i + 3)
#define P16(i) P4(i) P4(i + 4) P4(i + 8) P4(i + 12)
#define P64(i) P16(i) P16(i + 16) P16(i + 32) P16(i + 48)
#define P256 P64(0) P64(64) P64(128) P64(192)
#define DBSAD(name, T)                                                                  \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(T, b, pb); (void)pc;                                           \
    T r = a;                                                                            \
    switch ((int)k) { P256 }                                                            \
    STORE(r);                                                                           \
  }
#define F _mm_dbsad_epu8
DBSAD(dbsad128, __m128i)
#undef F
#define F _mm256_dbsad_epu8
DBSAD(dbsad256, __m256i)
#undef F
#define F _mm512_dbsad_epu8
DBSAD(dbsad512, __m512i)
#undef F

#define E(n) {#n, n}
static const struct op BINOPS[] = {
    E(packsswb), E(packssdw), E(packuswb), E(packusdw), E(pavgb), E(pavgw), E(pmaddubsw), E(pmaddwd),
    E(pmulhrsw), E(pmulhw), E(pmulhuw), E(psadbw), E(pshufb), E(pshufb_const),
    E(kadd8), E(kadd16), E(kadd32), E(kadd64), E(ktestz8), E(ktestc8), E(ktestz16), E(ktestc16),
    E(ktestz32), E(ktestc32), E(ktestz64), E(ktestc64),
    E(bcastmb128), E(bcastmb256), E(bcastmb512), E(bcastmw128), E(bcastmw256), E(bcastmw512)};
static const struct op CONF[] = {E(conflict_d128), E(conflict_d256), E(conflict_d512),
                                 E(conflict_q128), E(conflict_q256), E(conflict_q512)};
static const struct op SAD[] = {E(dbsad128), E(dbsad256), E(dbsad512)};

int main(void) {
  for (unsigned t = 0; t < sizeof BINOPS / sizeof BINOPS[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < 2000; it++) {
      uint8_t a[64], b[64], o[64] = {0};
      fill_mix(a);
      fill_mix(b);
      BINOPS[t].fn(a, b, 0, rnd(), o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", BINOPS[t].name, (unsigned long long)h);
  }
  // conflict: few distinct values, so that equal elements are common
  for (unsigned t = 0; t < sizeof CONF / sizeof CONF[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < 2000; it++) {
      uint8_t a[64], o[64] = {0};
      int w = t < 3 ? 4 : 8, m = 1 + (int)(rnd() % 8);
      uint64_t base = rnd();
      for (int i = 0; i < 64; i += w) {
        uint64_t x = base * (1 + rnd() % m);
        memcpy(a + i, &x, w);
      }
      if (it % 16 == 0)
        memset(a, 0x5a, sizeof a);
      CONF[t].fn(a, 0, 0, 0, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", CONF[t].name, (unsigned long long)h);
  }
  for (unsigned t = 0; t < sizeof SAD / sizeof SAD[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int imm = 0; imm < 256; imm++)
      for (int it = 0; it < 8; it++) {
        uint8_t a[64], b[64], o[64] = {0};
        fill_mix(a);
        fill_random(b);
        SAD[t].fn(a, b, 0, imm, o);
        h = fnv_buf(h, o, 64);
      }
    printf("%s %016llx\n", SAD[t].name, (unsigned long long)h);
  }
  return 0;
}
