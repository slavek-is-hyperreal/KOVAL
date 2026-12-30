// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 6.1: half values on a 32-bit target without SSE2. Previously the conversion functions
// of the run-time library returned a half in xmm0 while code without SSE2 read eax, so CASE 1 to 9
// were refused. Now SWARog lowers them to pure integer bitcode helpers returning i16 (eax).
// CASE 0: what was already allowed (F16C intrinsics, extensions, compares, moves) stays right.
// With -DRUN_CASE, each CASE 1..9 includes a main() that checks f() against exact expected bits.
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

#if defined(RUN_CASE) && CASE >= 1 && CASE <= 9
int printf(const char *, ...);
void *memcpy(void *, const void *, __SIZE_TYPE__);
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;
static u16 hbits(_Float16 h) { u16 r; memcpy(&r, &h, 2); return r; }
static _Float16 hval(u16 b) { _Float16 r; memcpy(&r, &b, 2); return r; }
static int eq16(u16 got, u16 want) { return got == want; }
static void chk(int *bad, int i, u16 got, u16 want) {
  if (!eq16(got, want)) {
    printf("CASE %d [%d]: got %04x, want %04x\n", CASE, i, got, want);
    (*bad)++;
  }
}
int main(void) {
  int bad = 0;
  _Float16 r;
#if CASE == 1
  static const u32 in[] = {0x00000000u, 0x80000000u, 0x3f800000u, 0x3f801000u, 0x3f803000u,
                           0x33000000u, 0x33000001u, 0x477fef00u, 0x477ff000u, 0xff800000u,
                           0x7f800001u, 0xffa02000u};
  static const u16 want[] = {0x0000, 0x8000, 0x3c00, 0x3c00, 0x3c02,
                             0x0000, 0x0001, 0x7bff, 0x7c00, 0xfc00,
                             0x7e00, 0xff01};
  for (int i = 0; i < (int)(sizeof(in) / sizeof(in[0])); i++) {
    float x; memcpy(&x, &in[i], 4);
    f(&r, &x);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 2
  static const u64 in[] = {0x0000000000000000ull, 0x8000000000000000ull, 0x3ff0000000000000ull,
                           0x3ff0020000000000ull, 0x3ff0020000000001ull, 0x3e60000000000000ull,
                           0x3e60000000000001ull, 0x0000000000000001ull, 0x40effde000000000ull,
                           0x40effe0000000000ull, 0x7ff0000000000001ull, 0xfff4040000000000ull};
  static const u16 want[] = {0x0000, 0x8000, 0x3c00,
                             0x3c00, 0x3c01, 0x0000,
                             0x0001, 0x0000, 0x7bff,
                             0x7c00, 0x7e00, 0xff01};
  for (int i = 0; i < (int)(sizeof(in) / sizeof(in[0])); i++) {
    double x; memcpy(&x, &in[i], 8);
    f(&r, &x);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 3
  static const int in[] = {0, 1, -1, 2049, 2051, -2049, 65519, 65520, -65519, -65520, 0x7fffffff, (int)0x80000000u};
  static const u16 want[] = {0x0000, 0x3c00, 0xbc00, 0x6800, 0x6802, 0xe800, 0x7bff, 0x7c00, 0xfbff, 0xfc00, 0x7c00, 0xfc00};
  for (int i = 0; i < (int)(sizeof(in) / sizeof(in[0])); i++) {
    f(&r, &in[i]);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 4
  static const u64 in[] = {0ull, 1ull, 2049ull, 2051ull, 65519ull, 65520ull, 0x100000001ull, ~0ull};
  static const u16 want[] = {0x0000, 0x3c00, 0x6800, 0x6802, 0x7bff, 0x7c00, 0x7c00, 0x7c00};
  for (int i = 0; i < (int)(sizeof(in) / sizeof(in[0])); i++) {
    f(&r, &in[i]);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 5
  static const u16 a[] = {0x3c00, 0xbc00, 0x0000, 0x7c00, 0x3c00, 0x3c00, 0x7c05, 0x3c00};
  static const u16 b[] = {0x4200, 0x4200, 0x0000, 0xfc00, 0x0000, 0x8000, 0x3c00, 0xfc03};
  static const u16 want[] = {0x3555, 0xb555, 0xfe00, 0xfe00, 0x7c00, 0xfc00, 0x7e05, 0xfe03};
  for (int i = 0; i < (int)(sizeof(a) / sizeof(a[0])); i++) {
    _Float16 x[2] = {hval(a[i]), hval(b[i])};
    f(&r, x);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 6
  static const u16 in[] = {0x43ff, 0x0001, 0x0000, 0x8000, 0xbc00, 0x7c00, 0x7c05, 0x4000};
  static const u16 want[] = {0x3fff, 0x0c00, 0x0000, 0x8000, 0xfe00, 0x7c00, 0x7e05, 0x3da8};
  for (int i = 0; i < (int)(sizeof(in) / sizeof(in[0])); i++) {
    _Float16 x = hval(in[i]);
    f(&r, &x);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 7
  static const struct { u64 m; u16 se; u16 want; } tc[] = {
      {0x0000000000000000ull, 0x0000, 0x0000},
      {0x0000000000000000ull, 0x8000, 0x8000},
      {0x8000000000000000ull, 0x3fff, 0x3c00},
      {0x8010000000000000ull, 0x3fff, 0x3c00},
      {0x8010000000000001ull, 0x3fff, 0x3c01},
      {0x8000000000000000ull, 0x3fff - 25, 0x0000},
      {0x8000000000000001ull, 0x3fff - 25, 0x0001},
      {0x8000000000000000ull, 0x7fff, 0x7c00},
      {0x8000000000000000ull, 0xffff, 0xfc00},
      {0x8020000000000001ull, 0xffff, 0xfe01},
  };
  for (int i = 0; i < (int)(sizeof(tc) / sizeof(tc[0])); i++) {
    unsigned char buf[16] = {0};
    long double x;
    memcpy(buf, &tc[i].m, 8);
    memcpy(buf + 8, &tc[i].se, 2);
    memcpy(&x, buf, sizeof(x));
    f(&r, &x);
    chk(&bad, i, hbits(r), tc[i].want);
  }
#elif CASE == 8
  static const u16 a[] = {0x3c00, 0xc000, 0x8000, 0x0000, 0xfc00, 0x4200, 0x3c00, 0x7e05};
  static const u16 b[] = {0x4000, 0xbc00, 0x0000, 0x8000, 0x7c00, 0xfc00, 0x7e05, 0x3c00};
  static const u16 want[] = {0x4000, 0xbc00, 0x0000, 0x0000, 0x7c00, 0x4200, 0x3c00, 0x3c00};
  for (int i = 0; i < (int)(sizeof(a) / sizeof(a[0])); i++) {
    _Float16 x[2] = {hval(a[i]), hval(b[i])};
    f(&r, x);
    chk(&bad, i, hbits(r), want[i]);
  }
#elif CASE == 9
  static const u16 init[] = {0x0000, 0x8000, 0x3c00, 0xbc00, 0x6800, 0x7bff, 0x7c00, 0x7c05};
  static const u16 want_old[] = {0x0000, 0x8000, 0x3c00, 0xbc00, 0x6800, 0x7bff, 0x7c00, 0x7c05};
  static const u16 want_new[] = {0x3c00, 0x3c00, 0x4000, 0x0000, 0x6800, 0x7bff, 0x7c00, 0x7e05};
  for (int i = 0; i < (int)(sizeof(init) / sizeof(init[0])); i++) {
    u16 mem = init[i];
    f(&r, (_Atomic _Float16 *)&mem);
    chk(&bad, i * 2, hbits(r), want_old[i]);
    chk(&bad, i * 2 + 1, mem, want_new[i]);
  }
#endif
  return bad != 0;
}
#endif
