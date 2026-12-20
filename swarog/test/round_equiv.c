// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Rounding to an integer and half <-> float, which LLVM turns into libm / compiler-rt calls
// on a target without SSE4.1 / F16C:
//  * roundps/pd/ss/sd with every direction, 128 and 256 bit;
//  * the generic forms: floor, ceil, trunc, roundeven, rint, nearbyint, round (scalar, vector,
//    and a vector width that is no register width);
//  * fpext of half (vcvtph2ps): all 65536 inputs; fptrunc to half (vcvtps2ph, MXCSR.RC);
//    arithmetic, compares and conversions written on _Float16.
// Every test runs under 8 MXCSR settings (RC, DAZ, FTZ) with NaNs of both kinds, signed
// zeros and denormals. Prints "<name>_<setting> <hash>"; the oracle is the native
// instruction (SDE -hsw). Front end: -mavx -mf16c.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 1500
#endif

typedef void (*tfn)(const uint8_t *a, const uint8_t *b, uint8_t *o);
#define FN(n) __attribute__((noinline)) static void n(const uint8_t *a, const uint8_t *b, uint8_t *o)
#define LPS(p) _mm_loadu_ps((const float *)(p))
#define LPD(p) _mm_loadu_pd((const double *)(p))

// ---- the instructions ----
#define RND(k)                                                                                  \
  FN(ps_##k) { (void)b; _mm_storeu_ps((float *)o, _mm_round_ps(LPS(a), k)); }                    \
  FN(pd_##k) { (void)b; _mm_storeu_pd((double *)o, _mm_round_pd(LPD(a), k)); }                   \
  FN(ss_##k) { _mm_storeu_ps((float *)o, _mm_round_ss(LPS(b), LPS(a), k)); }                     \
  FN(sd_##k) { _mm_storeu_pd((double *)o, _mm_round_sd(LPD(b), LPD(a), k)); }                    \
  FN(ps256_##k) { (void)b; _mm256_storeu_ps((float *)o, _mm256_round_ps(_mm256_loadu_ps((const float *)a), k)); } \
  FN(pd256_##k) { (void)b; _mm256_storeu_pd((double *)o, _mm256_round_pd(_mm256_loadu_pd((const double *)a), k)); }
RND(0) RND(1) RND(2) RND(3) RND(4)

// ---- generic IR ----
typedef float f8 __attribute__((ext_vector_type(8)));
typedef float f3 __attribute__((ext_vector_type(3)));
typedef double d4 __attribute__((ext_vector_type(4)));
#define GEN(n)                                                                                  \
  FN(n##_f32) { (void)b; float x; memcpy(&x, a, 4); x = __builtin_##n##f(x); memcpy(o, &x, 4); }  \
  FN(n##_f64) { (void)b; double x; memcpy(&x, a, 8); x = __builtin_##n(x); memcpy(o, &x, 8); }    \
  FN(n##_v8f32) { (void)b; f8 x; memcpy(&x, a, 32); x = __builtin_elementwise_##n(x); memcpy(o, &x, 32); } \
  FN(n##_v3f32) { (void)b; f3 x = {0}; memcpy(&x, a, 12); x = __builtin_elementwise_##n(x); memcpy(o, &x, 12); } \
  FN(n##_v4f64) { (void)b; d4 x; memcpy(&x, a, 32); x = __builtin_elementwise_##n(x); memcpy(o, &x, 32); }
GEN(floor) GEN(ceil) GEN(trunc) GEN(roundeven) GEN(rint) GEN(nearbyint) GEN(round)

// ---- half ----
typedef _Float16 h4 __attribute__((ext_vector_type(4)));
typedef _Float16 h8 __attribute__((ext_vector_type(8)));
typedef float f4 __attribute__((ext_vector_type(4)));
FN(ph2ps) { (void)b; _mm_storeu_ps((float *)o, _mm_cvtph_ps(_mm_loadu_si128((const __m128i *)a))); }
FN(ph2ps256) { (void)b; _mm256_storeu_ps((float *)o, _mm256_cvtph_ps(_mm_loadu_si128((const __m128i *)a))); }
FN(sh2ss) { (void)b; uint16_t h; memcpy(&h, a, 2); float f = _cvtsh_ss(h); memcpy(o, &f, 4); }
FN(h2d) { (void)b; _Float16 h; memcpy(&h, a, 2); double f = h; memcpy(o, &f, 8); }
FN(f2h) { (void)b; float f; memcpy(&f, a, 4); _Float16 h = (_Float16)f; memcpy(o, &h, 2); }
FN(f2h_v4) { (void)b; f4 f; memcpy(&f, a, 16); h4 h = __builtin_convertvector(f, h4); memcpy(o, &h, 8); }
FN(f2h_v8) { (void)b; f8 f; memcpy(&f, a, 32); h8 h = __builtin_convertvector(f, h8); memcpy(o, &h, 16); }
FN(h_ops) {
  _Float16 x, y, r; float z; memcpy(&x, a, 2); memcpy(&y, b, 2);
  r = x + y; z = r == r ? (float)r : 0; memcpy(o, &z, 4); // (which NaN an add returns depends on operand order)
  r = x * y; z = r == r ? (float)r : 0; memcpy(o + 4, &z, 4);
  o[8] = x < y; o[9] = x == y; o[10] = x != y;
  int v = x == x && x > -60000 && x < 60000 ? (int)x : 7; memcpy(o + 12, &v, 4);
  memcpy(&v, b, 4); r = (_Float16)v; memcpy(o + 16, &r, 2);
  unsigned u; memcpy(&u, b, 4); r = (_Float16)(u & 0x1FFFF); memcpy(o + 18, &r, 2);
}

// ---- inputs ----
static uint32_t in32[8000];
static uint64_t in64[8000];
static unsigned n32, n64;
static void inputs(void) {
  static const uint32_t m32[] = {0, 1, 2, 0x3FFFFF, 0x400000, 0x400001, 0x7FFFFE, 0x7FFFFF};
  static const uint64_t m64[] = {0, 1, 0x7FFFFFFFFFFFFull, 0x8000000000000ull, 0x8000000000001ull, 0xFFFFFFFFFFFFFull};
  for (unsigned e = 0; e < 512; e++) // every sign and exponent
    for (unsigned k = 0; k < 14; k++)
      in32[n32++] = e << 23 | (k < 8 ? m32[k] : (uint32_t)rnd() & 0x7FFFFF);
  for (int k = -100; k <= 100; k++) // halves and their neighbours
    for (int d = -1; d <= 1; d++) {
      float f = (float)k * 0.5f; uint32_t u; memcpy(&u, &f, 4); in32[n32++] = u + (uint32_t)d;
    }
  for (unsigned e = 0; e < 4096; e++) // dense where fractions end, sparse elsewhere
    if (e % 16 < 2 || (e & 2047) == 2047 || ((e & 2047) >= 1020 && (e & 2047) <= 1080)) for (unsigned k = 0; k < 7; k++)
      in64[n64++] = (uint64_t)e << 52 | (k < 6 ? m64[k] : rnd() >> 12);
  for (int k = -100; k <= 100; k++)
    for (int d = -1; d <= 1; d++) {
      double f = (double)k * 0.5; uint64_t u; memcpy(&u, &f, 8); in64[n64++] = u + (uint64_t)(int64_t)d;
    }
  static const int big[] = {23, 24, 31, 32, 33, 51, 52, 53, 62, 63, 64};
  for (unsigned i = 0; i < sizeof big / sizeof big[0]; i++)
    for (int k = -8; k <= 8; k++) {
      double f = (double)(1ull << (big[i] / 2)) * (double)(1ull << (big[i] - big[i] / 2)) + k * 0.25;
      memcpy(&in64[n64++], &f, 8); f = -f; memcpy(&in64[n64++], &f, 8);
    }
}

enum Kind { F32 = 1, F64, HALF, HALF2 };
struct Test { const char *name; tfn fn; int kind; unsigned csrs; }; // csrs: bit per setting
#define T(n, k) {#n, n, k, 255},
#define RT(k) T(ps_##k, F32) T(pd_##k, F64) T(ss_##k, F32) T(sd_##k, F64) T(ps256_##k, F32) T(pd256_##k, F64)
#define GTC(n, c) {#n "_f32", n##_f32, F32, c}, {#n "_f64", n##_f64, F64, c}, {#n "_v8f32", n##_v8f32, F32, c}, \
  {#n "_v3f32", n##_v3f32, F32, c}, {#n "_v4f64", n##_v4f64, F64, c},
#define GT(n) GTC(n, 255)
static const struct Test tests[] = {
    RT(0) RT(1) RT(2) RT(3) RT(4) GT(floor) GT(ceil) GT(trunc) GT(roundeven) GT(rint) GT(nearbyint)
    // native code adds 0.5 - 1ulp and truncates: only RC = nearest gives C's round()
    GTC(round, 0x71)
    T(ph2ps, HALF) T(ph2ps256, HALF) T(sh2ss, HALF) T(h2d, HALF) T(f2h, F32) T(f2h_v4, F32) T(f2h_v8, F32)
    T(h_ops, HALF2)
};
static const struct { const char *name; unsigned csr; } csrs[8] = {
    {"rc0", 0x1F80}, {"rc1", 0x3F80}, {"rc2", 0x5F80}, {"rc3", 0x7F80},
    {"daz", 0x1FC0}, {"ftz", 0x9F80}, {"dazftz", 0x9FC0}, {"all", 0xDFC0}};

static uint64_t run(const struct Test *t, unsigned csr) {
  uint64_t h = 0xCBF29CE484222325ull;
  unsigned n = t->kind == F32 ? n32 : t->kind == F64 ? n64 : 65536;
  for (unsigned i = 0; i < n + ITERS; i++) {
    uint64_t v[4], w[4], o[4] = {0, 0, 0, 0};
    for (int l = 0; l < 4; l++) { v[l] = rnd(); w[l] = rnd(); }
    uint32_t u[8]; uint16_t s[16];
    memcpy(u, v, 32); memcpy(s, v, 32);
    // element 0 sees every listed input (the other elements the following ones), then random
    // bits; half of these get an exponent from 2^-3 up to where every value is an integer
    if (t->kind == F32) {
      for (unsigned l = 0; l < 8; l++)
        if (i < n) u[l] = in32[(i + l) % n];
        else if (i & 1) u[l] = (u[l] & 0x807FFFFFu) | ((124 + (u[l] >> 23 & 255) % 28) << 23);
      memcpy(v, u, 32);
    } else if (t->kind == F64) {
      for (unsigned l = 0; l < 4; l++)
        if (i < n) v[l] = in64[(i + l) % n];
        else if (i & 1) v[l] = (v[l] & 0x800FFFFFFFFFFFFFull) | ((1020 + (v[l] >> 52 & 2047) % 58) << 52);
    } else {
      for (unsigned l = 0; l < 16; l++)
        if (i < n && !(l && t->kind == HALF2)) s[l] = (uint16_t)(i + l * 4099);
      memcpy(v, s, 32);
    }
    _mm_setcsr(csr);
    t->fn((const uint8_t *)v, (const uint8_t *)w, (uint8_t *)o);
    _mm_setcsr(0x1F80);
    for (int l = 0; l < 4; l++) { h = (h ^ o[l]) * 0x100000001B3ull; h ^= h >> 29; }
  }
  return h;
}

int main(void) {
  inputs();
  for (unsigned i = 0; i < sizeof tests / sizeof tests[0]; i++)
    for (unsigned c = 0; c < 8; c++)
      if (tests[i].csrs >> c & 1) {
        rng_state = 0x9E3779B97F4A7C15ull + i * 0x1234567ull;
        printf("%s_%s %016llx\n", tests[i].name, csrs[c].name, (unsigned long long)run(&tests[i], csrs[c].csr));
      }
  return 0;
}
