// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 6.1: half values on a 32-bit target without SSE2. The conversion functions of the run-time library return
// a half in xmm0, code for such a target reads eax. CASE 1 to 9: a half is computed, SWARog must refuse. CASE 0:
// what it takes is right (exit 0). The file is compiled for F16C or SSE2.
#define __MM_MALLOC_H
#if CASE == 1
void f(_Float16 *r, const float *x) { *r = (_Float16)*x; }
#elif CASE == 2
void f(_Float16 *r, const double *x) { *r = (_Float16)*x; }
#elif CASE == 3
void f(_Float16 *r, const int *x) { *r = (_Float16)*x; }
#elif CASE == 4
void f(_Float16 *r, const unsigned long long *x) { *r = (_Float16)*x; }
#elif CASE == 5
void f(_Float16 *r, const _Float16 *x) { *r = x[0] / x[1]; }
#elif CASE == 6
void f(_Float16 *r, const _Float16 *x) { *r = __builtin_sqrtf16(*x); }
#elif CASE == 7
void f(_Float16 *r, const long double *x) { *r = (_Float16)*x; }
#elif CASE == 8
void f(_Float16 *r, const _Float16 *x) { *r = __builtin_elementwise_max(x[0], x[1]); }
#elif CASE == 9
void f(_Float16 *r, _Atomic _Float16 *x) { *r = __c11_atomic_fetch_add(x, 1.0f16, 5); }
#else
#include <immintrin.h>
int printf(const char *, ...);
#define NI __attribute__((noinline))
typedef unsigned short u16;
NI void up4(float *o, const u16 *h) { _mm_storeu_ps(o, _mm_cvtph_ps(_mm_loadu_si128((const __m128i *)h))); }
NI float up1(u16 h) { return _cvtsh_ss(h); }
NI u16 down(float f) { return _cvtss_sh(f, 0); }
NI float widen(const _Float16 *h) { return *h; }
NI double widen2(const _Float16 *h) { return *h; }
NI int whole(const _Float16 *h) { return (int)*h; }
NI int less(const _Float16 *a, const _Float16 *b) { return *a < *b; }
NI void move(_Float16 *d, const _Float16 *s, int c) { *d = c ? s[0] : s[1]; }
static unsigned bits(float f) { union { float f; unsigned u; } v = {f}; return v.u; }
int main(void) {
  static const u16 in[8] = {0x3c00, 0xc000, 0x0001, 0x7bff, 0x7c00, 0x8000, 0x4500, 0x7d01};
  static const unsigned want[7] = {0x3f800000, 0xc0000000, 0x33800000, 0x477fe000, 0x7f800000, 0x80000000, 0x40a00000};
  const _Float16 *h = (const _Float16 *)in;
  float o[4];
  u16 m;
  int bad = 0;
  up4(o, in);
  for (int i = 0; i < 4; i++) bad += bits(o[i]) != want[i];
  for (int i = 0; i < 7; i++)
    bad += bits(up1(in[i])) != want[i], bad += bits(widen(h + i)) != want[i], bad += bits((float)widen2(h + i)) != want[i];
  for (int i = 0; i < 7; i++) bad += down(up1(in[i])) != in[i];
  bad += whole(h + 6) != 5, bad += whole(h + 1) != -2, bad += !less(h + 1, h), bad += less(h, h + 1);
  move((_Float16 *)&m, h + 6, 1), bad += m != 0x4500, move((_Float16 *)&m, h + 6, 0), bad += m != 0x7d01;
  printf("wrong: %d\n", bad);
  return bad != 0;
}
#endif
