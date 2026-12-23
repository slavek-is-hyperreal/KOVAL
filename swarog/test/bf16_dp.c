// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// VDPBF16PS in 128, 256 and 512 bits, plain, merge- and zero-masked, under every MXCSR mode.
// The native instructions on an SDE chip are the oracle (test/groups/bf16.sh).
#include "bf16_common.h"

// The accumulator of a lane: random, or (one in four) the negated product of its odd pair, so
// that the sum cancels and every bit of the product shows.
static uint32_t mul32(uint16_t a, uint16_t b) {
  union { uint32_t u; float f; } x = {(uint32_t)a << 16}, y = {(uint32_t)b << 16}, p;
  _mm_setcsr(0x1F80);
  _mm_store_ss(&p.f, _mm_mul_ss(_mm_set_ss(x.f), _mm_set_ss(y.f)));
  return p.u;
}
static void gen(V512 *s, V512 *a, V512 *b) {
  *a = gen16(); *b = gen16(); *s = gen32();
  for (int i = 0; i < 16; i++)
    if ((rnd() & 3) == 0) {
      uint32_t p = mul32(a->w[2 * i + 1], b->w[2 * i + 1]) ^ 0x80000000u ^ (uint32_t)(rnd() & 3);
      // which NaN a product of two NaNs gives depends on the order the compiler picks
      if ((p & 0x7fffffffu) <= 0x7f800000u) s->d[i] = p;
    }
}
NI static __m128 f_128(__m128 s, __m128bh a, __m128bh b) { return _mm_dpbf16_ps(s, a, b); }
NI static __m128 m_128(__m128 s, __mmask8 k, __m128bh a, __m128bh b) { return _mm_mask_dpbf16_ps(s, k, a, b); }
NI static __m128 z_128(__mmask8 k, __m128 s, __m128bh a, __m128bh b) { return _mm_maskz_dpbf16_ps(k, s, a, b); }
static void t_128(void) {
  uint64_t h = H0, hm = H0, hz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 s, a, b;
    gen(&s, &a, &b);
    __mmask8 k = (__mmask8)rnd(), k2 = (__mmask8)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_128(_mm_loadu_ps((const float *)s.d), (__m128bh)_mm_loadu_si128((const __m128i *)a.b), (__m128bh)_mm_loadu_si128((const __m128i *)b.b)));
      UNDER(MODES[m], hm, m_128(_mm_loadu_ps((const float *)s.d), k, (__m128bh)_mm_loadu_si128((const __m128i *)a.b), (__m128bh)_mm_loadu_si128((const __m128i *)b.b)));
      UNDER(MODES[m], hz, z_128(k2, _mm_loadu_ps((const float *)s.d), (__m128bh)_mm_loadu_si128((const __m128i *)a.b), (__m128bh)_mm_loadu_si128((const __m128i *)b.b)));
    }
  }
  put("dpbf16_128", h); put("mask_dpbf16_128", hm); put("maskz_dpbf16_128", hz);
}
NI static __m256 f_256(__m256 s, __m256bh a, __m256bh b) { return _mm256_dpbf16_ps(s, a, b); }
NI static __m256 m_256(__m256 s, __mmask8 k, __m256bh a, __m256bh b) { return _mm256_mask_dpbf16_ps(s, k, a, b); }
NI static __m256 z_256(__mmask8 k, __m256 s, __m256bh a, __m256bh b) { return _mm256_maskz_dpbf16_ps(k, s, a, b); }
static void t_256(void) {
  uint64_t h = H0, hm = H0, hz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 s, a, b;
    gen(&s, &a, &b);
    __mmask8 k = (__mmask8)rnd(), k2 = (__mmask8)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_256(_mm256_loadu_ps((const float *)s.d), (__m256bh)_mm256_loadu_si256((const __m256i *)a.b), (__m256bh)_mm256_loadu_si256((const __m256i *)b.b)));
      UNDER(MODES[m], hm, m_256(_mm256_loadu_ps((const float *)s.d), k, (__m256bh)_mm256_loadu_si256((const __m256i *)a.b), (__m256bh)_mm256_loadu_si256((const __m256i *)b.b)));
      UNDER(MODES[m], hz, z_256(k2, _mm256_loadu_ps((const float *)s.d), (__m256bh)_mm256_loadu_si256((const __m256i *)a.b), (__m256bh)_mm256_loadu_si256((const __m256i *)b.b)));
    }
  }
  put("dpbf16_256", h); put("mask_dpbf16_256", hm); put("maskz_dpbf16_256", hz);
}
NI static __m512 f_512(__m512 s, __m512bh a, __m512bh b) { return _mm512_dpbf16_ps(s, a, b); }
NI static __m512 m_512(__m512 s, __mmask16 k, __m512bh a, __m512bh b) { return _mm512_mask_dpbf16_ps(s, k, a, b); }
NI static __m512 z_512(__mmask16 k, __m512 s, __m512bh a, __m512bh b) { return _mm512_maskz_dpbf16_ps(k, s, a, b); }
static void t_512(void) {
  uint64_t h = H0, hm = H0, hz = H0;
  for (int i = 0; i < ITERS; i++) {
    V512 s, a, b;
    gen(&s, &a, &b);
    __mmask16 k = (__mmask16)rnd(), k2 = (__mmask16)rnd();
    for (int m = 0; m < NMODES; m++) {
      UNDER(MODES[m], h, f_512(_mm512_loadu_ps((const float *)s.d), (__m512bh)_mm512_loadu_si512((const void *)a.b), (__m512bh)_mm512_loadu_si512((const void *)b.b)));
      UNDER(MODES[m], hm, m_512(_mm512_loadu_ps((const float *)s.d), k, (__m512bh)_mm512_loadu_si512((const void *)a.b), (__m512bh)_mm512_loadu_si512((const void *)b.b)));
      UNDER(MODES[m], hz, z_512(k2, _mm512_loadu_ps((const float *)s.d), (__m512bh)_mm512_loadu_si512((const void *)a.b), (__m512bh)_mm512_loadu_si512((const void *)b.b)));
    }
  }
  put("dpbf16_512", h); put("mask_dpbf16_512", hm); put("maskz_dpbf16_512", hz);
}
// Named cases, one lane each: accumulator, even and odd element of a, even and odd of b.
// Tiny after rounding or not, overflow of a product that the accumulator takes back, order
// of the two pairs, 0 * infinity, denormal * infinity, every place a NaN can be.
static const struct { uint32_t c; uint16_t a0, a1, b0, b1; } D[] = {
  {0x00800000, 0x9a00, 0, 0x1980, 0}, {0x00800000, 0x9a00, 0, 0x1a00, 0}, {0x00800000, 0x9a00, 0, 0x1a80, 0},
  {0x00800000, 0, 0x9a00, 0, 0x1980}, {0x00800000, 0, 0x9a00, 0, 0x1a00}, {0x80800000, 0x1a00, 0, 0x1980, 0},
  {0x80800000, 0x1a00, 0, 0x1a00, 0}, {0x00800001, 0x9a00, 0, 0x1a00, 0}, {0x00800000, 0x2000, 0x9a00, 0x2000, 0x1a00},
  {0, 0x2000, 0x2000, 0x1f80, 0x9f80}, {0, 0x1a00, 0, 0x1a00, 0}, {0x80000000, 0x9a00, 0, 0x1a00, 0},
  {0xff800000, 0, 0x7f00, 0, 0x7f00}, {0xff7fffff, 0x7f00, 0, 0x4000, 0}, {0xff7fffff, 0, 0x5f80, 0, 0x5f80},
  {0x3f800000, 0x3380, 0x3f80, 0x3f80, 0x3380}, {0x3f800000, 0x3f80, 0x3380, 0x3380, 0x3f80}, {0x3f800001, 0x3380, 0x3380, 0x3f80, 0x3f80},
  {0x80000000, 0x8000, 0x8000, 0, 0}, {0, 0x3f80, 0xbf80, 0x3f80, 0x3f80}, {0x80000000, 0x3f80, 0xbf80, 0x3f80, 0x3f80},
  {0x3f800000, 0x007f, 0, 0x7f80, 0}, {0x3f800000, 0, 0x7f80, 0, 0x807f}, {0x007fffff, 0, 0, 0, 0}, {0x807fffff, 0x3f80, 0, 0x0080, 0},
  {0x807fffff, 0, 0x3f80, 0, 0x0080},
  {0, 0x7f81, 0x7f82, 0x7f83, 0x7f84}, {0, 0x3f80, 0x7f82, 0x7f83, 0x7f84}, {0, 0x3f80, 0x7f82, 0x3f80, 0x7f84},
  {0x7fa00005, 0x3f80, 0x3f80, 0x3f80, 0x7f84}, {0x7fa00005, 0, 0x7f80, 0, 0}, {0x7fa00005, 0x7f80, 0, 0, 0},
  {0xffa00005, 0x3f80, 0x3f80, 0x3f80, 0x3f80}, {0, 0x7f80, 0xffc7, 0, 0x3f80}, {0, 0xffc7, 0x7f80, 0x3f80, 0},
  {0xff800000, 0x7f80, 0, 0x3f80, 0}, {0x7f800000, 0, 0xff80, 0, 0x3f80}, {0, 0x7f80, 0xff80, 0x3f80, 0x3f80},
};
#define ND ((int)(sizeof D / sizeof *D))
static void t_named(void) {
  uint64_t h = H0;
  for (int i = 0; i < ND; i++) {
    V512 s, a, b;
    for (int l = 0; l < 16; l++) { // the case of lane l is i + l
      int c = (i + l) % ND;
      s.d[l] = D[c].c; a.w[2 * l] = D[c].a0; a.w[2 * l + 1] = D[c].a1; b.w[2 * l] = D[c].b0; b.w[2 * l + 1] = D[c].b1;
    }
    for (int m = 0; m < NMODES; m++)
      UNDER(MODES[m], h, f_512(_mm512_loadu_ps((const float *)s.d), (__m512bh)_mm512_loadu_si512((const void *)a.b),
                               (__m512bh)_mm512_loadu_si512((const void *)b.b)));
    float o[16];
    _mm512_storeu_ps(o, f_512(_mm512_loadu_ps((const float *)s.d), (__m512bh)_mm512_loadu_si512((const void *)a.b),
                              (__m512bh)_mm512_loadu_si512((const void *)b.b)));
    uint32_t u; memcpy(&u, o, 4);
    printf("case%02d %08x\n", i, u);
  }
  put("dpbf16_named", h);
}

int main(void) {
  t_named(); t_128(); t_256(); t_512();
  return 0;
}
