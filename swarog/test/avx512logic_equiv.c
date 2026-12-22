// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// vpternlogd/q with every immediate at every width, and the AVX-512 shifts by
// an immediate or an int count: pslli/psrli/psrai of words, dwords and qwords,
// with the 128 and 256-bit psraiq. Counts are tested as run-time values (so
// that the pass sees the intrinsic at every optimisation level) and as
// constants, including 0, width-1, width and very large ones.
#include "equiv_common.h"

#define ITERS 64

#define P1(i) case i: r = F(a, b, c, i); break;
#define P4(i) P1(i) P1(i + 1) P1(i + 2) P1(i + 3)
#define P16(i) P4(i) P4(i + 4) P4(i + 8) P4(i + 12)
#define P64(i) P16(i) P16(i + 16) P16(i + 32) P16(i + 48)
#define P256 P64(0) P64(64) P64(128) P64(192)

#define TERN(name, T)                                                                          \
  __attribute__((noinline)) static void name(int imm, const void *pa, const void *pb,          \
                                             const void *pc, void *o) {                        \
    T a, b, c, r = {0};                                                                        \
    memcpy(&a, pa, sizeof a); memcpy(&b, pb, sizeof b); memcpy(&c, pc, sizeof c);              \
    switch (imm) { P256 }                                                                      \
    memcpy(o, &r, sizeof r);                                                                   \
  }
#define F _mm_ternarylogic_epi32
TERN(tern_d128, __m128i)
#undef F
#define F _mm256_ternarylogic_epi32
TERN(tern_d256, __m256i)
#undef F
#define F _mm512_ternarylogic_epi32
TERN(tern_d512, __m512i)
#undef F
#define F _mm_ternarylogic_epi64
TERN(tern_q128, __m128i)
#undef F
#define F _mm256_ternarylogic_epi64
TERN(tern_q256, __m256i)
#undef F
#define F _mm512_ternarylogic_epi64
TERN(tern_q512, __m512i)
#undef F

// A shift by a run-time count and by each of some constants.
#define SHIFT(name, T, F, W)                                                                   \
  __attribute__((noinline)) static void name(int which, unsigned n, const void *pa, void *o) { \
    T a, r;                                                                                    \
    memcpy(&a, pa, sizeof a);                                                                  \
    switch (which) {                                                                           \
    case 1: r = F(a, 0); break;                                                                \
    case 2: r = F(a, 7); break;                                                                \
    case 3: r = F(a, W - 1); break;                                                            \
    case 4: r = F(a, W); break;                                                                \
    case 5: r = F(a, 255); break;                                                              \
    default: r = F(a, n); break;                                                               \
    }                                                                                          \
    memcpy(o, &r, sizeof r);                                                                   \
  }
SHIFT(pslli_w512, __m512i, _mm512_slli_epi16, 16)
SHIFT(pslli_d512, __m512i, _mm512_slli_epi32, 32)
SHIFT(pslli_q512, __m512i, _mm512_slli_epi64, 64)
SHIFT(psrli_w512, __m512i, _mm512_srli_epi16, 16)
SHIFT(psrli_d512, __m512i, _mm512_srli_epi32, 32)
SHIFT(psrli_q512, __m512i, _mm512_srli_epi64, 64)
SHIFT(psrai_w512, __m512i, _mm512_srai_epi16, 16)
SHIFT(psrai_d512, __m512i, _mm512_srai_epi32, 32)
SHIFT(psrai_q512, __m512i, _mm512_srai_epi64, 64)
SHIFT(psrai_q256, __m256i, _mm256_srai_epi64, 64)
SHIFT(psrai_q128, __m128i, _mm_srai_epi64, 64)

static void fill(uint8_t *p) {
  for (int i = 0; i < 64; i += 8) {
    uint64_t x = rnd();
    memcpy(p + i, &x, 8);
  }
}

static uint64_t hash(uint64_t h, const uint8_t *o) {
  for (int i = 0; i < 64; i++)
    h = fnv_byte(h, o[i]);
  return h;
}

int main(void) {
  static const struct { const char *name; void (*fn)(int, const void *, const void *, const void *, void *); } T[] = {
      {"ternlog_d128", tern_d128}, {"ternlog_d256", tern_d256}, {"ternlog_d512", tern_d512},
      {"ternlog_q128", tern_q128}, {"ternlog_q256", tern_q256}, {"ternlog_q512", tern_q512}};
  for (unsigned t = 0; t < sizeof T / sizeof T[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int imm = 0; imm < 256; imm++)
      for (int it = 0; it < ITERS / 8; it++) {
        uint8_t a[64], b[64], c[64], o[64] = {0};
        fill(a); fill(b); fill(c);
        T[t].fn(imm, a, b, c, o);
        h = hash(h, o);
      }
    printf("%s %016llx\n", T[t].name, (unsigned long long)h);
  }
  static const struct { const char *name; void (*fn)(int, unsigned, const void *, void *); } S[] = {
      {"pslli_w512", pslli_w512}, {"pslli_d512", pslli_d512}, {"pslli_q512", pslli_q512},
      {"psrli_w512", psrli_w512}, {"psrli_d512", psrli_d512}, {"psrli_q512", psrli_q512},
      {"psrai_w512", psrai_w512}, {"psrai_d512", psrai_d512}, {"psrai_q512", psrai_q512},
      {"psrai_q256", psrai_q256}, {"psrai_q128", psrai_q128}};
  static const unsigned counts[] = {0, 1, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 255, 256,
                                    0x7fffffffu, 0x80000000u, 0x80000001u, 0xffffffffu};
  for (unsigned t = 0; t < sizeof S / sizeof S[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < ITERS; it++) {
      uint8_t a[64], o[64] = {0};
      fill(a);
      for (unsigned k = 0; k < sizeof counts / sizeof counts[0]; k++) {
        S[t].fn(0, counts[k], a, o);
        h = hash(h, o);
      }
      for (int which = 1; which <= 5; which++) {
        S[t].fn(which, 0, a, o);
        h = hash(h, o);
      }
    }
    printf("%s %016llx\n", S[t].name, (unsigned long long)h);
  }
  return 0;
}
