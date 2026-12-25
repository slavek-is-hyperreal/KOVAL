// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B float512: inputs and MXCSR modes shared by the equivalence programs. Operands are
// read through a volatile pointer, so nothing is constant; every line is "<name> <hash>".
#ifndef SWAROG_FLOAT512_COMMON_H
#define SWAROG_FLOAT512_COMMON_H
#include "equiv_common.h"

// MXCSR settings: nearest, down, up, zero, then FTZ+DAZ, DAZ with up, FTZ with down.
#define NCSR 7
static const unsigned csr_of[NCSR] = {0x1F80, 0x3F80, 0x5F80, 0x7F80, 0x9FC0, 0x5FC0, 0xBF80};
static const char *const csr_name[NCSR] = {"rn", "rd", "ru", "rz", "ftzdaz", "ru-daz", "rd-ftz"};

static const uint16_t half_edge[] = {
    0x0000, 0x8000, 0x0001, 0x8001, 0x03FF, 0x83FF, 0x0400, 0x8400, 0x3C00, 0xBC00, 0x3C01, 0x3BFF,
    0x3800, 0x4000, 0x7BFF, 0xFBFF, 0x7C00, 0xFC00, 0x7E00, 0xFE00, 0x7E01, 0x7D01, 0xFD55, 0x1400,
    0x0C00, 0x2000, 0x5BFF, 0x6400};
static const uint32_t single_edge[] = {
    0x00000000, 0x80000000, 0x00000001, 0x80000001, 0x007FFFFF, 0x807FFFFF, 0x00800000, 0x80800000,
    0x3F800000, 0xBF800000, 0x3F000000, 0xBF000000, 0x3FC00000, 0x40200000, 0xC0200000, 0x3F7FFFFF,
    0x4B000000, 0x4B000001, 0x4EFFFFFF, 0x4F000000, 0xCF000000, 0xCF000001, 0x4F7FFFFF, 0x4F800000,
    0x5EFFFFFF, 0x5F000000, 0xDF000000, 0x5F7FFFFF, 0x5F800000, 0x7F7FFFFF, 0xFF7FFFFF, 0x7F800000,
    0xFF800000, 0x7FC00000, 0xFFC00000, 0x7FC00123, 0x7F800001, 0xFF812345, 0x34000000, 0xB3000000,
    0x477FF000, 0x33800000, 0x33000000};
static const uint64_t double_edge[] = {
    0x0000000000000000ull, 0x8000000000000000ull, 0x0000000000000001ull, 0x8000000000000001ull,
    0x000FFFFFFFFFFFFFull, 0x0010000000000000ull, 0x8010000000000000ull, 0x3FF0000000000000ull,
    0xBFF0000000000000ull, 0x3FE0000000000000ull, 0xBFE0000000000000ull, 0x3FF8000000000000ull,
    0x4004000000000000ull, 0xC004000000000000ull, 0x3FEFFFFFFFFFFFFFull, 0x41DFFFFFFFC00000ull,
    0x41E0000000000000ull, 0xC1E0000000000000ull, 0xC1E0000000200000ull, 0x41EFFFFFFFE00000ull,
    0x41F0000000000000ull, 0x43DFFFFFFFFFFFFFull, 0x43E0000000000000ull, 0xC3E0000000000000ull,
    0x43EFFFFFFFFFFFFFull, 0x43F0000000000000ull, 0x4330000000000000ull, 0x7FEFFFFFFFFFFFFFull,
    0xFFEFFFFFFFFFFFFFull, 0x7FF0000000000000ull, 0xFFF0000000000000ull, 0x7FF8000000000000ull,
    0xFFF8000000000000ull, 0x7FF8000000000123ull, 0x7FF0000000000001ull, 0xFFF0000123456789ull,
    0x3690000000000000ull, 0x36A0000000000000ull, 0x380FFFFFFFFFFFFFull, 0x3810000000000000ull,
    0x47EFFFFFE0000000ull, 0x47EFFFFFF0000000ull};
#define COUNTOF(a) (sizeof(a) / sizeof((a)[0]))

static uint16_t rnd_half(void) {
  uint64_t r = rnd();
  switch (r & 3) {
  case 0: return half_edge[(r >> 8) % COUNTOF(half_edge)];
  case 1: return (uint16_t)(((r >> 16) & 0x83FF) | ((13 + ((r >> 8) % 5)) << 10)); // near 1: cancellation
  default: return (uint16_t)(r >> 16);
  }
}
static uint32_t rnd_single(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: case 1: return single_edge[(r >> 8) % COUNTOF(single_edge)];
  case 2: return (uint32_t)(((r >> 32) & 0x807FFFFF) | ((126 + ((r >> 8) % 8)) << 23)); // small
  case 3: return (uint32_t)(((r >> 32) & 0x807FFFFF) | ((149 + ((r >> 8) % 70)) % 255 << 23)); // int limits
  case 4: return (uint32_t)((r >> 32) & 0x80FFFFFF); // denormal and tiny
  default: return (uint32_t)(r >> 16);
  }
}
static uint64_t rnd_double(void) {
  uint64_t r = rnd(), s = rnd();
  switch (r & 7) {
  case 0: case 1: return double_edge[(r >> 8) % COUNTOF(double_edge)];
  case 2: return (s & 0x800FFFFFFFFFFFFFull) | ((uint64_t)(1022 + ((r >> 8) % 8)) << 52);
  case 3: return (s & 0x800FFFFFFFFFFFFFull) | ((uint64_t)(1045 + ((r >> 8) % 70)) << 52);
  case 4: return (s & 0x800FFFFFF0000000ull) | ((uint64_t)(870 + ((r >> 8) % 280)) << 52); // float range
  case 5: return s & 0x801FFFFFFFFFFFFFull;
  default: return s;
  }
}
static uint64_t rnd_int(void) {
  uint64_t r = rnd(), s = rnd();
  switch (r & 3) {
  case 0: return s >> ((r >> 8) % 64);
  case 1: return (uint64_t)0 - (s >> ((r >> 8) % 64));
  case 2: return (1ull << ((r >> 8) % 64)) + ((r >> 16) % 5) - 2;
  default: return s;
  }
}
static void fill16(uint16_t *p, int n) { for (int i = 0; i < n; i++) p[i] = rnd_half(); }
static void fill32(uint32_t *p, int n) { for (int i = 0; i < n; i++) p[i] = rnd_single(); }
static void fill64(uint64_t *p, int n) { for (int i = 0; i < n; i++) p[i] = rnd_double(); }
static void filli(uint64_t *p, int n) { for (int i = 0; i < n; i++) p[i] = rnd_int(); }
static uint64_t hbytes(uint64_t h, const void *p, int n) {
  const uint8_t *b = (const uint8_t *)p;
  for (int i = 0; i < n; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
#define SEED 0xCBF29CE484222325ull
#endif

// Operand pairs: every second iteration b repeats or neighbours a (equal values, ties,
// signed zeros); lanes near each other also give cancellation.
typedef union {
  uint32_t d[16];
  uint64_t q[8];
  __m128 xs; __m256 ys; __m512 zs;
  __m128d xd; __m256d yd; __m512d zd;
  __m128i xi; __m256i yi; __m512i zi;
} V;
static void fillv(V *a, int dbl) {
  if (dbl) fill64(a->q, 8); else fill32(a->d, 16);
}
static void pair(V *a, V *b, int dbl, int it) {
  fillv(a, dbl);
  fillv(b, dbl);
  if (it & 1)
    for (int i = 0; i < (dbl ? 8 : 16); i++) {
      uint64_t r = rnd();
      if (dbl) {
        if (r & 1) b->q[i] = a->q[i] ^ ((r & 2) ? 0x8000000000000000ull : 0) ^ ((r & 4) ? (r >> 8) & 3 : 0);
      } else if (r & 1)
        b->d[i] = a->d[i] ^ ((r & 2) ? 0x80000000u : 0) ^ ((r & 4) ? (uint32_t)(r >> 8) & 3 : 0);
    }
}
#define IN(type, p) (*(const volatile type *)(p))
typedef void (*opf)(const V *a, const V *b, const V *c, unsigned m, V *o);
// VOP(name, result type, expression of a, b, c (V pointers) and the mask m)
#define VOP(name, type, expr)                                                            \
  __attribute__((noinline)) static void name(const V *a, const V *b, const V *c, unsigned m, V *o) { \
    type r = expr;                                                                       \
    memcpy(o, &r, sizeof r);                                                             \
  }
struct opent { const char *n; opf f; int dbl; };
// Every op, every MXCSR mode: the results and the control bits of MXCSR afterwards (rounding
// control, masks, FTZ, DAZ; the exception flags are not compared).
static void run_ops(const struct opent *ops, unsigned count, int iters,
                    void (*prep)(V *, V *, V *, int dbl, int it)) {
  for (unsigned k = 0; k < count; k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x9E3779B97F4A7C15ull + 977 * (k + 1);
      for (int it = 0; it < iters; it++) {
        V a, b, c, o;
        memset(&o, 0, sizeof o);
        prep(&a, &b, &c, ops[k].dbl, it);
        unsigned mask = (it % 5 == 0) ? 0xFFFF : (it % 5 == 1) ? 0 : (unsigned)rnd();
        _mm_setcsr(csr_of[m]);
        ops[k].f(&a, &b, &c, mask, &o);
        unsigned after = _mm_getcsr();
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, sizeof o);
        h = fnv_u64(h, after & 0xFFC0);
      }
      printf("%s-%s %016llx\n", ops[k].n, csr_name[m], (unsigned long long)h);
    }
}
static void prep_pair(V *a, V *b, V *c, int dbl, int it) {
  pair(a, b, dbl, it);
  fillv(c, dbl);
}
