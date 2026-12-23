// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Inputs, MXCSR modes and hashing of the bf16 equivalence tests (group bf16). Every element is
// drawn on its own: a special value, an exponent near an edge of float, or random bits.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 1500
#endif
#define NI __attribute__((noinline))

// default; round down, up, toward zero; DAZ; FTZ; everything; every exception unmasked; every
// flag already set. None of these instructions may follow or change any of it.
static const unsigned MODES[] = {0x1F80, 0x3F80, 0x5F80, 0x7F80, 0x1FC0, 0x9F80, 0xFFC0, 0x0000, 0x1FBF};
#define NMODES ((int)(sizeof MODES / sizeof *MODES))

static uint16_t el16(void) {
  static const uint16_t E[24] = {0,      0x8000, 0x0001, 0x807f, 0x007f, 0x0080, 0x8080, 0x7f80, 0xff80, 0x7f81, 0xff81, 0x7fc1,
                                 0xffc2, 0x7f7f, 0xff7f, 0x3f80, 0xbf80, 0x3f81, 0x1a00, 0x9a00, 0x1980, 0x9980, 0x0400, 0x7c01};
  static const uint16_t X[14] = {0, 1, 0x19, 0x1a, 0x33, 0x34, 0x3f, 0x40, 0x5f, 0x7f, 0xbf, 0xc0, 0xfd, 0xfe};
  uint64_t r = rnd();
  if ((r & 3) == 0) return E[(r >> 8) % 24];
  if ((r & 3) == 1) return (uint16_t)(r >> 16);
  unsigned e = X[(r >> 8) % 14] + ((r >> 16) & 1);
  return (uint16_t)(((r >> 20) & 1) << 15 | e << 7 | (((r >> 24) & 1) ? (r >> 32) & 0x7f : (r >> 32) & 3));
}
// float bits: for conversions (ties and their neighbours, both ends) and accumulators
static uint32_t el32(void) {
  static const uint32_t E[20] = {0,          0x80000000, 1,          0x80000001, 0x007fffff, 0x00800000, 0x80800000,
                                 0x00800001, 0x7f800000, 0xff800000, 0x7f7fffff, 0xff7fffff, 0x7fa00001, 0xffc00123,
                                 0x3f800000, 0x00ffffff, 0x7f7f8000, 0x7f7f7fff, 0x007f8000, 0x7f800001};
  static const uint32_t L[8] = {0x7fff, 0x8000, 0x8001, 0x17fff, 0x18000, 0x18001, 0, 0xffff};
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: return E[(r >> 8) % 20];
  case 1: return ((uint32_t)(r >> 16) & 0xfffe0000u) | L[(r >> 8) & 7];
  case 2: return ((r >> 8) & 0x80000000u) | (0x00800000u + ((r >> 16) & 7) - ((r >> 24) & 7)); // around the smallest normal
  case 3: return ((uint32_t)(r >> 16) & 0x807fffffu) | (((r >> 50) & 3) << 23);
  default: return (uint32_t)(r >> 16);
  }
}
typedef union { uint32_t d[16]; uint16_t w[32]; uint8_t b[64]; } V512;
static V512 gen16(void) { V512 v; for (int i = 0; i < 32; i++) v.w[i] = el16(); return v; }
static V512 gen32(void) { V512 v; for (int i = 0; i < 16; i++) v.d[i] = el32(); return v; }

static uint64_t hbytes(uint64_t h, const void *p, int n) {
  const uint8_t *b = (const uint8_t *)p;
  for (int i = 0; i < n; i++) h = fnv_byte(h, b[i]);
  return h;
}
#define H0 0xcbf29ce484222325ull
#define HASH(h, x) do { __typeof__(x) t_ = (x); (h) = hbytes(h, &t_, sizeof t_); } while (0)
// the result of x, computed under mode m, and MXCSR as the operation left it
#define UNDER(m, h, x) do { _mm_setcsr(m); __typeof__(x) r_ = (x); unsigned c_ = _mm_getcsr(); _mm_setcsr(0x1F80); \
    HASH(h, r_); HASH(h, c_); } while (0)
static void put(const char *n, uint64_t h) { printf("%s %016llx\n", n, (unsigned long long)h); }
