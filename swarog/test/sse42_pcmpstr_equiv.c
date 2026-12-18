// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 2: pcmpistri/pcmpistrm/pcmpestri/pcmpestrm and the flag forms
// (a, c, o, s, z) for EVERY imm8 (element format x aggregation x polarity x
// output select; 128 values, bit 7 is reserved). One test line per imm8; each
// line hashes all fourteen outputs of random + edge-case strings. Build with
// -msse4.2 at the front end. The native instruction (SDE -nhm) is the oracle.
#include "equiv_common.h"

#ifndef PITERS
#define PITERS 3000
#endif

static const uint16_t alpha8[] = {0, 1, 2, 3, 'a', 'b', 0x7F, 0x80, 0x81, 0xFE, 0xFF};
static const uint16_t alpha16[] = {0, 1, 2, 3, 0x61, 0x7FFF, 0x8000, 0x8001, 0xFFFE, 0xFFFF, 0x100};
static const int32_t lens[] = {0, 1, 2, 3, 5, 7, 8, 9, 15, 16, 17, 20, 31, 100, 0x7FFFFFFF,
                               -1, -2, -3, -7, -8, -9, -15, -16, -17, -100, (int32_t)0x80000000,
                               (int32_t)0x80000001};
#define NLENS (sizeof lens / sizeof lens[0])

// One string of 16 bytes / 8 words. Shapes: random, small alphabet, with a
// NUL inserted at a random position (garbage after it), prefix of another.
static void gen_str(uint8_t s[16], int words) {
  unsigned n = words ? 8 : 16;
  int shape = (int)(rnd() % 6);
  for (unsigned i = 0; i < n; i++) {
    uint16_t v;
    switch (shape) {
    case 0: v = (uint16_t)rnd(); break;
    case 1: v = words ? alpha16[rnd() % 4 + 1] : alpha8[rnd() % 3 + 1]; break; // tiny, no NUL
    case 2: v = words ? alpha16[rnd() % 11] : alpha8[rnd() % 11]; break;
    case 3: v = (uint16_t)(1 + rnd() % 3); break;
    case 4: v = (uint16_t)(rnd() % 3 ? 1 + rnd() % 2 : rnd()); break;
    default: v = (uint16_t)(0x60 + rnd() % 8); break;
    }
    if (words) memcpy(s + 2 * i, &v, 2); else s[i] = (uint8_t)v;
  }
  if (rnd() % 2) { // embed a NUL (garbage may follow it)
    unsigned p = (unsigned)(rnd() % (n + 1));
    if (p < n) {
      if (words) { uint16_t z = 0; memcpy(s + 2 * p, &z, 2); } else s[p] = 0;
    }
  }
}

static __m128i load(const uint8_t s[16]) { return _mm_loadu_si128((const __m128i *)s); }

#define MIX(v) (h = fnv_m128(h, (v)))
#define MIXI(v) (h = fnv_u64(h, (uint64_t)(uint32_t)(v)))

#define ONE(IMM)                                                                  \
  case (IMM): {                                                                   \
    MIXI(_mm_cmpistri(a, b, (IMM)));                                              \
    MIX(_mm_cmpistrm(a, b, (IMM)));                                               \
    MIXI(_mm_cmpistra(a, b, (IMM)));                                              \
    MIXI(_mm_cmpistrc(a, b, (IMM)));                                              \
    MIXI(_mm_cmpistro(a, b, (IMM)));                                              \
    MIXI(_mm_cmpistrs(a, b, (IMM)));                                              \
    MIXI(_mm_cmpistrz(a, b, (IMM)));                                              \
    MIXI(_mm_cmpestri(a, la, b, lb, (IMM)));                                      \
    MIX(_mm_cmpestrm(a, la, b, lb, (IMM)));                                       \
    MIXI(_mm_cmpestra(a, la, b, lb, (IMM)));                                      \
    MIXI(_mm_cmpestrc(a, la, b, lb, (IMM)));                                      \
    MIXI(_mm_cmpestro(a, la, b, lb, (IMM)));                                      \
    MIXI(_mm_cmpestrs(a, la, b, lb, (IMM)));                                      \
    MIXI(_mm_cmpestrz(a, la, b, lb, (IMM)));                                      \
    break;                                                                        \
  }
#define R4(b) ONE((b) + 0) ONE((b) + 1) ONE((b) + 2) ONE((b) + 3)
#define R16(b) R4((b) + 0) R4((b) + 4) R4((b) + 8) R4((b) + 12)
#define R128 R16(0) R16(16) R16(32) R16(48) R16(64) R16(80) R16(96) R16(112)

static uint64_t run_imm(unsigned imm, uint64_t h, __m128i a, __m128i b, int la, int lb) {
  switch (imm) {
    R128
  default: break;
  }
  return h;
}

int main(void) {
  for (unsigned imm = 0; imm < 128; imm++) {
    int words = imm & 1;
    rng_state = 0x9E3779B97F4A7C15ull + imm * 0x1234567ull;
    uint64_t h = 0xCBF29CE484222325ull;
    // edge cases: empty / full / all-equal / all-NUL strings x lengths
    {
      uint8_t z[16] = {0}, f[16], ab[16];
      for (int i = 0; i < 16; i++) { f[i] = 1 + (i % 3); ab[i] = (uint8_t)(0x61 + (i & 1)); }
      const uint8_t *E[] = {z, f, ab};
      for (int x = 0; x < 3; x++)
        for (int y = 0; y < 3; y++)
          for (unsigned p = 0; p < NLENS; p++)
            h = run_imm(imm, h, load(E[x]), load(E[y]), lens[p], lens[(p * 7 + 3) % NLENS]);
    }
    for (int it = 0; it < PITERS; it++) {
      uint8_t sa[16], sb[16];
      gen_str(sa, words);
      if (rnd() % 3 == 0) {
        // B contains a prefix of A at a random offset (substring search), or equals A
        memcpy(sb, sa, 16);
        if (rnd() % 2) {
          uint8_t t[16];
          gen_str(t, words);
          unsigned off = (unsigned)(rnd() % (words ? 8 : 16)), es = words ? 2 : 1, n = words ? 8 : 16;
          for (unsigned i = off; i < n; i++)
            memcpy(sb + es * i, sa + es * (i - off), es);
          for (unsigned i = 0; i < off; i++)
            memcpy(sb + es * i, t + es * i, es);
        }
      } else
        gen_str(sb, words);
      int la = lens[rnd() % NLENS], lb = lens[rnd() % NLENS];
      if (rnd() % 2) la = (int)(rnd() % 20) - 2;
      if (rnd() % 2) lb = (int)(rnd() % 20) - 2;
      h = run_imm(imm, h, load(sa), load(sb), la, lb);
    }
    printf("pcmpstr_imm_%02x %016llx\n", imm, (unsigned long long)h);
  }
  return 0;
}
