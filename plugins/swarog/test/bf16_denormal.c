// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Denormal __bf16 values. An ordinary cast, a sign operation and arithmetic keep them, as C and IEEE 754 say, also in
// code compiled for AVX512_BF16; vcvtneps2bf16 gives a zero, and only the intrinsics are that instruction. The expected
// values are computed here with integers: a native clang build for AVX512_BF16 loses such values
// (llvm-project#221052). Exit 0: every value is right. -DNATIVE_NE: the intrinsic of AVX-NE-CONVERT.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#define NI __attribute__((noinline))
typedef __bf16 V8 __attribute__((vector_size(16)));
typedef __bf16 V3 __attribute__((ext_vector_type(3)));
typedef float F8 __attribute__((vector_size(32)));
typedef float F3 __attribute__((ext_vector_type(3)));

static uint16_t bits(__bf16 v) { uint16_t u; memcpy(&u, &v, 2); return u; }
static __bf16 mk(uint16_t u) { __bf16 v; memcpy(&v, &u, 2); return v; }
static float flt(uint32_t u) { float f; memcpy(&f, &u, 4); return f; }
NI static __bf16 cast(float x) { return (__bf16)x; }
NI static __bf16 dcast(double x) { return (__bf16)x; }
NI static float ext(__bf16 x) { return x; }
NI static __bf16 minus(__bf16 x) { return -x; }
NI static __bf16 magnitude(__bf16 x) { return __builtin_fabsf(x); }
NI static __bf16 sign_of(__bf16 x, __bf16 y) { return __builtin_copysignf(x, y); }
NI static __bf16 same(__bf16 x) { float f = x; return f; }
NI static __bf16 plus(__bf16 x, __bf16 y) { return x + y; }
NI static __bf16 times(__bf16 x, float y) { return x * y; }
NI static V8 vminus(V8 x) { return -x; }
NI static V8 vplus(V8 x, V8 y) { return x + y; }
NI static V8 vcast(F8 x) { return __builtin_convertvector(x, V8); }
NI static V3 vcast3(F3 x) { return __builtin_convertvector(x, V3); }
NI static void loop(__bf16 *restrict d, const float *restrict s, int n) { for (int i = 0; i < n; i++) d[i] = (__bf16)s[i]; }
#ifdef NATIVE_NE
__attribute__((target("avx2,avxneconvert"))) NI static __m128i intrinsic(__m128 x) { return (__m128i)_mm_cvtneps_avx_pbh(x); }
#else
__attribute__((target("avx512f,avx512vl,avx512bf16"))) NI static __m128i intrinsic(__m128 x) { return (__m128i)_mm_cvtneps_pbh(x); }
#endif

// binary32 to bfloat16 by IEEE 754: nearest, ties to even; a NaN is quieted
static uint16_t want(uint32_t u) {
  uint32_t a = u & 0x7fffffff, r = a >> 16, low = a & 0xffff;
  if (a > 0x7f800000) return (u >> 16) | 0x40;
  if (low > 0x8000 || (low == 0x8000 && (r & 1))) r++;
  return (u >> 16 & 0x8000) | r;
}
static int bad;
static void eq(const char *what, uint32_t in, unsigned got, unsigned expected) {
  if (got != expected && bad++ < 12) printf("%s of %08x: got %04x, expected %04x\n", what, in, got, expected);
}

int main(void) {
  // every bf16 pattern but NaNs, whose payload and sign C leaves open
  for (uint32_t i = 0; i < 0x10000; i++) {
    if ((i & 0x7fff) > 0x7f80) continue;
    __bf16 x = mk(i);
    eq("-x", i, bits(minus(x)), i ^ 0x8000);
    eq("fabs", i, bits(magnitude(x)), i & 0x7fff);
    eq("copysign", i, bits(sign_of(x, mk(0x8000))), i | 0x8000);
    eq("float and back", i, bits(same(x)), i);
    eq("double and back", i, bits(dcast((double)ext(x))), i);
    V8 v = {x, x, x, x, x, x, x, x};
    uint16_t w[8];
    v = vminus(v); memcpy(w, &v, 16);
    eq("vector -x", i, w[5], i ^ 0x8000);
    if ((i & 0x7fff) < 0x100) eq("x + -0", i, bits(plus(x, mk(0x8000))), i);
  }
  // sums and products that fall among the denormals: the exact result is a bf16 value
  for (unsigned i = 0; i < 0x80; i++) {
    eq("smallest normal - x", i, bits(plus(mk(0x0080), mk(0x8000 | i))), 0x80 - i);
    eq("x * 2^20 * 2^-20", i, bits(times(times(mk(i), 0x1p20f), 0x1p-20f)), i);
    V8 a = {mk(0x0080), mk(i), mk(i)}, b = {mk(0x8000 | i), mk(0), mk(i)};
    uint16_t w[8];
    a = vplus(a, b); memcpy(w, &a, 16);
    eq("vector sum", i, w[0], 0x80 - i); eq("vector sum", i, w[1], i); eq("vector sum", i, w[2], 2 * i);
  }
  // floats around every rounding boundary of the denormals and the first normals, and a sample of all
  static const uint32_t low[] = {0, 1, 0x7fff, 0x8000, 0x8001, 0xffff};
  uint32_t r = 1;
  for (uint32_t i = 0; i < 0x40000; i++) {
    uint32_t u = i < 0x600 ? (i / 6) << 16 | low[i % 6] : (r = r * 1664525 + 1013904223);
    if (i >= 0x600 && (i & 3) == 0) u &= 0x80ffffff;
    if (i < 0x600 && (i & 1)) u |= 0x80000000;
    if ((u & 0x7fffffff) > 0x7f800000) continue;
    unsigned e = want(u);
    float f = flt(u), s[16];
    __bf16 d[16];
    eq("cast", u, bits(cast(f)), e);
    eq("cast of a double", u, bits(dcast(f)), e);
    for (int k = 0; k < 16; k++) s[k] = f;
    loop(d, s, 16);
    eq("loop", u, bits(d[3]), e); eq("loop", u, bits(d[15]), e);
    F8 g = {f, 0, 0, f, 0, 0, 0, f};
    V8 v = vcast(g);
    uint16_t w[8];
    memcpy(w, &v, 16);
    eq("vector cast", u, w[0], e); eq("vector cast", u, w[7], e);
    F3 h = {0, 0, f};
    V3 q = vcast3(h);
    eq("vector cast, 3 elements", u, bits(q[2]), e);
    // the instruction: a denormal float is a zero of its sign
    __m128i n = intrinsic(_mm_set1_ps(f));
    memcpy(w, &n, 16);
    eq("vcvtneps2bf16", u, w[1], (u & 0x7f800000) ? e : u >> 16 & 0x8000);
  }
  printf("bf16_denormal: %d wrong\n", bad);
  return bad != 0;
}
