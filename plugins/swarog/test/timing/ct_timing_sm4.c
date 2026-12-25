// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Timing of the lowered vsm4key4 / vsm4rnds4 (ct_timing.h): one measurement is a key schedule
// and the encryption of four blocks. The control looks bytes up in a table of one entry per
// cache line, flushed before each measurement. Build and run: run.sh.
#include <immintrin.h>
#include "ct_timing.h"

__attribute__((noinline)) static void sm4(const uint8_t *data, const uint8_t *key, uint8_t *out) {
  __m128i k = _mm_loadu_si128((const __m128i *)key), rk[8];
  for (int r = 0; r < 8; r++) {
    k = _mm_sm4key4_epi32(k, _mm_set1_epi32(0x01020304 * (r + 1)));
    rk[r] = k;
  }
  for (int b = 0; b < 4; b++) {
    __m128i x = _mm_loadu_si128((const __m128i *)(data + 16 * b));
    for (int r = 0; r < 8; r++) x = _mm_sm4rnds4_epi32(x, rk[r]);
    _mm_storeu_si128((__m128i *)(out + 16 * b), x);
  }
}

// Two tables, one indexed by data bytes and one by key bytes alone, so that the control leaks
// in both kinds of run.
static uint8_t table[2][256 * 64];
__attribute__((noinline)) static void leaky(const uint8_t *data, const uint8_t *key, uint8_t *out) {
  uint8_t s[16];
  for (int i = 0; i < 16; i++) s[i] = (uint8_t)(table[0][64 * data[i]] ^ table[1][64 * key[i]]);
  memcpy(out, s, 16);
}
static void flush(void) {
  for (int i = 0; i < 2 * 256; i++) _mm_clflush(&table[0][0] + 64 * i);
  _mm_mfence();
}

int main(int argc, char **argv) {
  for (int i = 0; i < 2 * 256; i++) (&table[0][0])[64 * i] = (uint8_t)(i * 167 + 13);
  const struct ct_target g[] = {{"control: table lookups", 64, 16, leaky, flush, 1},
                                {"sm4 (vsm4key4, vsm4rnds4)", 64, 16, sm4, 0, 0}};
  return ct_timing_main(argc, argv, g, 2);
}
