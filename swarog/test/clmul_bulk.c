// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Many-input check of the lowered pclmulqdq against the instruction, in one program: built
// once with -DBULK_SW through the plugin (the lowered code) and once without (the native
// instruction and main), then linked together and run on a CPU with PCLMULQDQ (or SDE).
//   clmul_bulk [N]: edge pairs with the 4 half selections, then N random pairs (default 10^7),
//   each with the 4 half selections and one of the 256 imm8 values in turn.
// Prints the counts and the number of differences; exit 1 on any difference.
#ifdef SWAROG_NOLIBC // 32-bit build without libc headers (as the other equivalence tests)
typedef unsigned long long uint64_t;
int printf(const char *, ...);
long atol(const char *);
#else
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#endif
#include <immintrin.h>

typedef __m128i (*clmul_fn)(__m128i, __m128i);
#define IMM16(X, h) X(h##0) X(h##1) X(h##2) X(h##3) X(h##4) X(h##5) X(h##6) X(h##7) \
  X(h##8) X(h##9) X(h##a) X(h##b) X(h##c) X(h##d) X(h##e) X(h##f)
#define IMM256(X) IMM16(X, 0x0) IMM16(X, 0x1) IMM16(X, 0x2) IMM16(X, 0x3) IMM16(X, 0x4) IMM16(X, 0x5) \
  IMM16(X, 0x6) IMM16(X, 0x7) IMM16(X, 0x8) IMM16(X, 0x9) IMM16(X, 0xa) IMM16(X, 0xb) IMM16(X, 0xc) \
  IMM16(X, 0xd) IMM16(X, 0xe) IMM16(X, 0xf)
#define F(I) static __m128i f##I(__m128i a, __m128i b) { return _mm_clmulepi64_si128(a, b, I); }
#define T(I) f##I,
IMM256(F)
#ifdef BULK_SW
const clmul_fn clmul_sw[256] = {IMM256(T)};
#else
extern const clmul_fn clmul_sw[256];
static const clmul_fn clmul_hw[256] = {IMM256(T)};
static uint64_t rs = 0x9E3779B97F4A7C15ull;
static uint64_t rnd(void) { rs ^= rs >> 12; rs ^= rs << 25; rs ^= rs >> 27; return rs * 0x2545F4914F6CDD1Dull; }
static long n_ops, n_bad;
static void one(unsigned imm, __m128i a, __m128i b) {
  __m128i x = clmul_sw[imm](a, b), y = clmul_hw[imm](a, b);
  n_ops++;
  if (_mm_movemask_epi8(_mm_cmpeq_epi8(x, y)) != 0xFFFF && n_bad++ < 5) {
    uint64_t p[2], q[2], r[2], s[2];
    _mm_storeu_si128((__m128i *)p, a); _mm_storeu_si128((__m128i *)q, b);
    _mm_storeu_si128((__m128i *)r, x); _mm_storeu_si128((__m128i *)s, y);
    printf("DIFF imm=%02x a=%016llx:%016llx b=%016llx:%016llx got %016llx:%016llx want %016llx:%016llx\n", imm,
           (unsigned long long)p[1], (unsigned long long)p[0], (unsigned long long)q[1], (unsigned long long)q[0],
           (unsigned long long)r[1], (unsigned long long)r[0], (unsigned long long)s[1], (unsigned long long)s[0]);
  }
}
static void four(__m128i a, __m128i b) { one(0x00, a, b); one(0x01, a, b); one(0x10, a, b); one(0x11, a, b); }
int main(int argc, char **argv) {
  long n = argc > 1 ? atol(argv[1]) : 10000000;
  uint64_t v[200];
  int k = 0;
  v[k++] = 0; v[k++] = ~0ull; v[k++] = 0x5555555555555555ull; v[k++] = 0xAAAAAAAAAAAAAAAAull;
  for (int i = 0; i < 4; i++) v[k++] = 0x1111111111111111ull << i;
  for (int i = 0; i < 64; i++) { v[k++] = 1ull << i; v[k++] = ~(1ull << i); v[k++] = (2ull << i) - 1; }
  for (int i = 0; i < k; i++)
    for (int j = 0; j < k; j++)
      four(_mm_set_epi64x((long long)v[i], (long long)~v[j]), _mm_set_epi64x((long long)v[i], (long long)v[j]));
  long edge = n_ops;
  for (long t = 0; t < n; t++) {
    uint64_t a0 = rnd(), a1 = rnd(), b0 = rnd(), b1 = rnd();
    if ((t & 3) == 1) { a0 &= rnd() & rnd(); b1 |= rnd() | rnd(); } // sparse times dense
    if ((t & 3) == 2) { a1 = v[rnd() % k]; b0 = v[rnd() % k]; }    // edge times random
    __m128i a = _mm_set_epi64x((long long)a1, (long long)a0), b = _mm_set_epi64x((long long)b1, (long long)b0);
    four(a, b);
    one((unsigned)(t & 255), a, b);
  }
  printf("clmul_bulk: %ld edge products, %ld random pairs, %ld products, %ld differ\n", edge, n, n_ops, n_bad);
  return n_bad != 0;
}
#endif
