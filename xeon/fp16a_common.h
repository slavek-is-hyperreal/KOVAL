// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: half operands for the equivalence programs, on the framework of
// float512_common.h (every operation in every MXCSR mode, one hash per line).
#ifndef SWAROG_FP16A_COMMON_H
#define SWAROG_FP16A_COMMON_H
#include "float512_common.h"

static int isnan16(uint16_t x) { return (x & 0x7FFF) > 0x7C00; }
static uint16_t get16(const V *v, int i) { uint16_t x; memcpy(&x, (const uint8_t *)v + 2 * i, 2); return x; }
static void put16(V *v, int i, uint16_t x) { memcpy((uint8_t *)v + 2 * i, &x, 2); }
// b now and then repeats or neighbours a (equal values, signed zeros, cancellation)
static void pair16(V *a, V *b, V *c) {
  for (int i = 0; i < 32; i++) {
    uint64_t r = rnd();
    put16(a, i, rnd_half());
    put16(b, i, (r & 7) == 0 ? (uint16_t)(get16(a, i) ^ ((r & 8) ? 0x8000 : 0) ^ ((r >> 8) & 3)) : rnd_half());
    put16(c, i, rnd_half());
  }
}
static void prep16(V *a, V *b, V *c, int dbl, int it) {
  (void)dbl; (void)it;
  pair16(a, b, c);
}
// for operations the compiler may commute: at most one NaN in a lane
static void prep16_1nan(V *a, V *b, V *c, int dbl, int it) {
  prep16(a, b, c, dbl, it);
  for (int i = 0; i < 32; i++)
    if (isnan16(get16(a, i)) && isnan16(get16(b, i)))
      put16(b, i, 0x3C00);
}
// no NaN at all (the reductions of minimum and maximum are compiled for "no NaN")
static void prep16_nonan(V *a, V *b, V *c, int dbl, int it) {
  prep16(a, b, c, dbl, it);
  for (int i = 0; i < 32; i++)
    if (isnan16(get16(a, i)))
      put16(a, i, (uint16_t)(get16(a, i) & 0x83FF));
}
// one NaN at most in the whole vector (reassociated sums and products)
static void prep16_onenan(V *a, V *b, V *c, int dbl, int it) {
  prep16_nonan(a, b, c, dbl, it);
  if (it % 3 == 0)
    put16(a, (int)(rnd() % 32), (uint16_t)(0x7C01 + rnd() % 0x3FF));
}
#define AH IN(__m512h, a)
#define BH IN(__m512h, b)
#define CH IN(__m512h, c)
#define AY IN(__m256h, a)
#define BY IN(__m256h, b)
#define CY IN(__m256h, c)
#define AX IN(__m128h, a)
#define BX IN(__m128h, b)
#define CX IN(__m128h, c)
#endif
