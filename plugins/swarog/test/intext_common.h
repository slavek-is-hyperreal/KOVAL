// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Inputs and hashing of the intext equivalence tests (group intext). Every 32-bit lane of an
// input is drawn on its own: an edge pattern or random bits.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 20000
#endif
#define NI __attribute__((noinline))

static uint32_t lane32(void) {
  static const uint32_t E[16] = {0, 1, 0xffffffffu, 0x80000000u, 0x7fffffffu, 0x80000001u, 0x80008000u, 0x7fff7fffu,
                                 0xffffffffu, 0x80808080u, 0x7f7f7f7fu, 0x00ff00ffu, 0xff00ff00u, 0x8000ffffu,
                                 0x7fffffffu, 0x00010001u};
  uint64_t r = rnd();
  return (r & 3) == 0 ? E[(r >> 2) & 15] : (uint32_t)(r >> 8);
}
typedef union { uint32_t d[16]; uint64_t q[8]; uint8_t b[64]; uint16_t w[32]; } V512;
static V512 gen(void) {
  V512 v;
  for (int i = 0; i < 16; i++) v.d[i] = lane32();
  return v;
}
#define LD128(v, i) _mm_loadu_si128((const __m128i *)((v).b + 16 * (i)))
#define LD256(v, i) _mm256_loadu_si256((const __m256i *)((v).b + 32 * (i)))
#define LD512(v) _mm512_loadu_si512((const void *)(v).b)
static uint64_t hbytes(uint64_t h, const void *p, int n) {
  const uint8_t *b = (const uint8_t *)p;
  for (int i = 0; i < n; i++) h = fnv_byte(h, b[i]);
  return h;
}
#define H0 0xcbf29ce484222325ull
#define HASH(h, x) do { __typeof__(x) t_ = (x); (h) = hbytes(h, &t_, sizeof t_); } while (0)
static void put(const char *n, uint64_t h) { printf("%s %016llx\n", n, (unsigned long long)h); }
