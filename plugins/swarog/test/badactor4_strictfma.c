// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 4.1: fused multiply-add of half values under -frounding-math or -ffp-model=strict. clang then writes
// llvm.experimental.constrained.fma, which the rule for llvm.fma on half does not take: the backend computes it as
// a float fmaf (or vfmadd..ps) and rounds the float to half, two roundings; a NaN operand is negated too.
// 0x3c20 * 0x3c10 lies exactly between two halves and the addend 2^-24 decides: up for +, down for -.
// Exit 0: one rounding, and a NaN keeps its sign.
#ifdef SWAROG_NOLIBC
int printf(const char *, ...);
#define __MM_MALLOC_H
#else
#include <stdio.h>
#endif
#include <immintrin.h>
#define NI __attribute__((noinline))
typedef unsigned short u16;
static u16 bits(__m128h v) { return (u16)_mm_cvtsi128_si32(_mm_castph_si128(v)); }
static __m512h all(u16 v) { return _mm512_castsi512_ph(_mm512_set1_epi16((short)v)); }
static __m128h one(u16 v) { return _mm_castsi128_ph(_mm_set1_epi16((short)v)); }
NI static u16 packed(u16 a, u16 b, u16 c) { return bits(_mm512_castph512_ph128(_mm512_fmadd_ph(all(a), all(b), all(c)))); }
NI static u16 minus(u16 a, u16 b, u16 c) { return bits(_mm512_castph512_ph128(_mm512_fmsub_ph(all(a), all(b), all(c)))); }
NI static u16 scalar(u16 a, u16 b, u16 c) { return bits(_mm_fmadd_sh(one(a), one(b), one(c))); }
int main(void) {
  static const u16 t[5][4] = {{0x3c20, 0x3c10, 0x0001, 0x3c31}, {0x3c20, 0x3c10, 0x8001, 0x3c30}, {0xbc20, 0x3c10, 0x8001, 0xbc31}, {0xbc20, 0x3c10, 0x0001, 0xbc30}, {0x3c20, 0x3c10, 0x7e01, 0x7e01}};
  int bad = 0;
  for (int i = 0; i < 5; i++) {
    u16 a = t[i][0], b = t[i][1], c = t[i][2], w = t[i][3], p = packed(a, b, c), s = scalar(a, b, c);
    u16 m = minus(a, b, (c & 0x7fff) > 0x7c00 ? c : c ^ 0x8000);
    if (p != w || s != w || m != w) printf("%04x * %04x + %04x: packed %04x, scalar %04x, fmsub %04x, expected %04x\n", a, b, c, p, s, m, w), bad++;
  }
  printf("wrong: %d\n", bad);
  return bad != 0;
}
