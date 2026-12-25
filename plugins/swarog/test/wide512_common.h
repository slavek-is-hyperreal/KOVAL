// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Shared helpers of the wide512 equivalence tests. Every operation is a noinline
// function OP(name) reading a, b, c (64 bytes each) and a mask k, writing o.
#ifndef SWAROG_WIDE512_COMMON_H
#define SWAROG_WIDE512_COMMON_H
#include "equiv_common.h"

typedef void (*opfn)(const uint8_t *, const uint8_t *, const uint8_t *, uint64_t, uint8_t *);
struct op { const char *name; opfn fn; };

#define OP(name)                                                                        \
  __attribute__((noinline)) static void name(const uint8_t *pa, const uint8_t *pb,      \
                                             const uint8_t *pc, uint64_t k, uint8_t *o)
#define LOAD(T, v, p) T v; memcpy(&v, p, sizeof v)
#define STORE(v) memcpy(o, &v, sizeof v)

static uint64_t fnv_buf(uint64_t h, const uint8_t *p, int n) {
  for (int i = 0; i < n; i++)
    h = fnv_byte(h, p[i]);
  return h;
}
static void fill_random(uint8_t *p) {
  for (int i = 0; i < 64; i += 8) {
    uint64_t x = rnd();
    memcpy(p + i, &x, 8);
  }
}
// Values at the saturation and sign boundaries of every width, in any lane.
static void fill_edges(uint8_t *p) {
  static const uint64_t E[] = {0, 1, 2, 0x7f, 0x80, 0x81, 0xff, 0x100, 0x7fff, 0x8000, 0x8001, 0xffff, 0x10000,
                               0x7fffffffu, 0x80000000u, 0x80000001u, 0xffffffffu, 0x100000000ull,
                               0x7fffffffffffffffull, 0x8000000000000000ull, 0xffffffffffffffffull,
                               0xffffffffffffff80ull, 0xffffffffffff8000ull, 0xffffffff80000000ull,
                               0xffffffffffffff7full, 0xffffffffffff7fffull, 0xffffffff7fffffffull};
  const int ne = sizeof E / sizeof E[0];
  int w = 1 << (rnd() % 4); // element size in bytes
  for (int i = 0; i < 64; i += w) {
    uint64_t x = rnd() % 3 ? E[rnd() % ne] : rnd();
    memcpy(p + i, &x, w);
  }
}
static void fill_mix(uint8_t *p) {
  if (rnd() & 1)
    fill_edges(p);
  else
    fill_random(p);
}
#endif
