// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Findings 5.1, 5.2 and 5.5 (outside review of AVX512-FP16). CASE 1: a float denormal that the compiler knows, to half
// under MXCSR.DAZ, is zero, whatever the rounding. CASE 2: reductions of half vectors whose length is no power of two
// see every element. CASE 5: rint and nearbyint of a half follow MXCSR.RC, also in 32-bit code. Exit 0: right.
#ifdef SWAROG_NOLIBC
#define __MM_MALLOC_H
#endif
#include <immintrin.h>
int printf(const char *, ...);
#define NI __attribute__((noinline))
typedef unsigned short u16;
static u16 bits(_Float16 x) { union { _Float16 f; u16 u; } v = {x}; return v.u; }
static u16 low(__m128h v) { return (u16)_mm_cvtsi128_si32(_mm_castph_si128(v)); }
static int bad;
static void is(const char *name, u16 got, u16 want) { if (got != want) printf("%s: got %04x, expected %04x\n", name, got, want), bad++; }
#if CASE == 1
#define UP (_MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC)
#define DOWN (_MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC)
int main(void) {
  u16 r[6];
  __m128h z = _mm_setzero_ph();
  _mm_setcsr(0x1FC0); // DAZ
  r[0] = low(_mm_cvt_roundss_sh(z, _mm_set_ss(0x1p-140f), UP));
  r[1] = low(_mm_cvt_roundss_sh(z, _mm_set_ss(-0x1p-140f), DOWN));
  r[2] = low(_mm256_castph256_ph128(_mm512_cvtx_roundps_ph(_mm512_set1_ps(0x1p-140f), UP)));
  _mm_setcsr(0x5FC0); // DAZ, up
  r[3] = low(_mm_cvtss_sh(z, _mm_set_ss(0x1p-140f)));
  r[4] = low(_mm_cvtxps_ph(_mm_set1_ps(0x1p-140f)));
  _mm_setcsr(0x5F80); // up without DAZ: the denormal counts (another one: the compiler may join equal conversions)
  r[5] = low(_mm_cvtss_sh(z, _mm_set_ss(0x1p-139f)));
  _mm_setcsr(0x1F80);
  is("cvt_roundss_sh up", r[0], 0), is("cvt_roundss_sh down", r[1], 0x8000), is("cvtx_roundps_ph up", r[2], 0);
  is("cvtss_sh", r[3], 0), is("cvtxps_ph", r[4], 0), is("cvtss_sh without DAZ", r[5], 1);
#elif CASE == 2
#define VEC(n) typedef _Float16 H##n __attribute__((ext_vector_type(n)));                             \
  NI _Float16 max##n(const _Float16 *p) { H##n v; __builtin_memcpy(&v, p, 2 * n); return __builtin_reduce_max(v); } \
  NI _Float16 min##n(const _Float16 *p) { H##n v; __builtin_memcpy(&v, p, 2 * n); return __builtin_reduce_min(v); }
VEC(2) VEC(3) VEC(5) VEC(6) VEC(7) VEC(8) VEC(12) VEC(15) VEC(24)
int main(void) {
  _Float16 a[24];
#define ONE(n) for (int k = 0; k < n; k++) {                                                          \
    for (int i = 0; i < n; i++) a[i] = 1; a[k] = 4; is("max" #n, bits(max##n(a)), 0x4400); a[k] = -4; is("min" #n, bits(min##n(a)), 0xc400); }
  ONE(2) ONE(3) ONE(5) ONE(6) ONE(7) ONE(8) ONE(12) ONE(15) ONE(24)
#elif CASE == 5
NI _Float16 ri(_Float16 x) { return __builtin_rintf16(x); }
NI _Float16 ne(_Float16 x) { return __builtin_elementwise_nearbyint(x); }
int main(void) {
  static const u16 in[8] = {0x3d00, 0xbd00, 0x3800, 0x3e00, 0x0001, 0x8001, 0x7c00, 0x63ff}; // 1.25 -1.25 .5 1.5 min -min inf 1023.5
  static const u16 want[4][8] = {{0x3c00, 0xbc00, 0, 0x4000, 0, 0x8000, 0x7c00, 0x6400}, {0x3c00, 0xc000, 0, 0x3c00, 0, 0xbc00, 0x7c00, 0x63fe},
    {0x4000, 0xbc00, 0x3c00, 0x4000, 0x3c00, 0x8000, 0x7c00, 0x6400}, {0x3c00, 0xbc00, 0, 0x3c00, 0, 0x8000, 0x7c00, 0x63fe}};
  for (int m = 0; m < 4; m++)
    for (int i = 0; i < 8; i++) {
      union { u16 u; _Float16 f; } v = {in[i]};
      _mm_setcsr(0x1F80 | m << 13);
      _Float16 a = ri(v.f), b = ne(v.f);
      _mm_setcsr(0x1F80);
      is("rint", bits(a), want[m][i]), is("nearbyint", bits(b), want[m][i]);
    }
#endif
  printf("wrong: %d\n", bad);
  return bad != 0;
}
