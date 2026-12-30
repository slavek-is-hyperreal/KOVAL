// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: pieces the equivalence programs share. Inputs are read through volatile
// pointers; every line is "<name>-<MXCSR mode> <hash>".
#ifndef SWAROG_FP16B_COMMON_H
#define SWAROG_FP16B_COMMON_H
#include "float512_common.h"

typedef union {
  uint16_t h[32];
  uint32_t d[16];
  uint64_t q[8];
  __m128 xs; __m256 ys; __m512 zs;
  __m128d xd; __m256d yd; __m512d zd;
  __m128i xi; __m256i yi; __m512i zi;
  __m128h xh; __m256h yh; __m512h zh;
} H;
typedef void (*hf)(const H *a, const H *c, unsigned m, H *o);
// HOP(name, result type, expression of a, c (H pointers) and the mask m)
#define HOP(name, type, expr)                                                   \
  __attribute__((noinline)) static void name(const H *a, const H *c, unsigned m, H *o) { \
    type r = expr;                                                              \
    memcpy(o, &r, sizeof r);                                                    \
  }
// a source (or destination) with every kind of half in it, signalling NaNs among them
static void other(H *c, int it) {
  for (int i = 0; i < 32; i++)
    c->h[i] = (uint16_t)(half_edge[(it + i) % COUNTOF(half_edge)] + ((i & 3) == 3 ? it : 0));
}
static unsigned mask_of(int it) { return it % 3 == 0 ? 0xFFFFFFFFu : it % 7 == 1 ? 0 : (unsigned)(it * 0x9E3779B1u) >> 3; }
// one call: MXCSR as mode k while it runs; the result and MXCSR's control bits afterwards
static uint64_t call1(uint64_t h, hf f, const H *a, const H *c, unsigned m, int k) {
  H o;
  memset(&o, 0, sizeof o);
  _mm_setcsr(csr_of[k]);
  f(a, c, m, &o);
  unsigned after = _mm_getcsr();
  _mm_setcsr(0x1F80);
  h = hbytes(h, &o, sizeof o);
  return fnv_u64(h, after & 0xFFC0);
}
#endif
