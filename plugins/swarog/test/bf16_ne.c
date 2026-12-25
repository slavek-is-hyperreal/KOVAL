// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX-NE-CONVERT: all 14 C functions, from unaligned memory, under every MXCSR mode. The native
// instructions on an SDE chip are the oracle (test/groups/bf16.sh).
//
// The half conversions under DAZ are not compared with SDE: the documentation says that a
// denormal half is converted to its value and that MXCSR is not consulted, SDE 10.17 gives a
// zero there. Built with -DKAT the program checks every half and bf16 value against the
// documented result in every mode instead, DAZ included, and prints the number of mistakes.
#include "bf16_common.h"

NI static __m128 f_bcstnebf16_128(const void *p) { return _mm_bcstnebf16_ps(p); }
NI static __m256 f_bcstnebf16_256(const void *p) { return _mm256_bcstnebf16_ps(p); }
NI static __m128 f_bcstnesh_128(const void *p) { return _mm_bcstnesh_ps(p); }
NI static __m256 f_bcstnesh_256(const void *p) { return _mm256_bcstnesh_ps(p); }
NI static __m128 f_cvtneebf16_128(const void *p) { return _mm_cvtneebf16_ps((const __m128bh *)p); }
NI static __m256 f_cvtneebf16_256(const void *p) { return _mm256_cvtneebf16_ps((const __m256bh *)p); }
NI static __m128 f_cvtneobf16_128(const void *p) { return _mm_cvtneobf16_ps((const __m128bh *)p); }
NI static __m256 f_cvtneobf16_256(const void *p) { return _mm256_cvtneobf16_ps((const __m256bh *)p); }
NI static __m128 f_cvtneeph_128(const void *p) { return _mm_cvtneeph_ps((const __m128h *)p); }
NI static __m256 f_cvtneeph_256(const void *p) { return _mm256_cvtneeph_ps((const __m256h *)p); }
NI static __m128 f_cvtneoph_128(const void *p) { return _mm_cvtneoph_ps((const __m128h *)p); }
NI static __m256 f_cvtneoph_256(const void *p) { return _mm256_cvtneoph_ps((const __m256h *)p); }
#ifndef KAT
NI static __m128bh f_cvtneps_128(const void *p) { return _mm_cvtneps_avx_pbh(_mm_loadu_ps((const float *)p)); }
NI static __m128bh f_cvtneps_256(const void *p) { return _mm256_cvtneps_avx_pbh(_mm256_loadu_ps((const float *)p)); }

// half: not under DAZ (see above)
#define CONV(name, half, gen)                                                                  \
  static void t_##name(void) {                                                                  \
    uint64_t h = H0;                                                                            \
    for (int i = 0; i < 4 * ITERS; i++) {                                                       \
      V512 x = gen();                                                                           \
      const uint8_t *p = x.b + (rnd() & 7); /* any alignment */                                 \
      for (int m = 0; m < NMODES; m++)                                                          \
        if (!(half) || !(MODES[m] & 0x40)) UNDER(MODES[m], h, f_##name(p));                     \
    }                                                                                           \
    put(#name, h);                                                                              \
  }
CONV(bcstnebf16_128, 0, gen16) CONV(bcstnebf16_256, 0, gen16) CONV(bcstnesh_128, 1, gen16) CONV(bcstnesh_256, 1, gen16)
CONV(cvtneebf16_128, 0, gen16) CONV(cvtneebf16_256, 0, gen16) CONV(cvtneobf16_128, 0, gen16) CONV(cvtneobf16_256, 0, gen16)
CONV(cvtneeph_128, 1, gen16) CONV(cvtneeph_256, 1, gen16) CONV(cvtneoph_128, 1, gen16) CONV(cvtneoph_256, 1, gen16)
CONV(cvtneps_128, 0, gen32) CONV(cvtneps_256, 0, gen32)
int main(void) {
  t_bcstnebf16_128(); t_bcstnebf16_256(); t_bcstnesh_128(); t_bcstnesh_256();
  t_cvtneebf16_128(); t_cvtneebf16_256(); t_cvtneobf16_128(); t_cvtneobf16_256();
  t_cvtneeph_128(); t_cvtneeph_256(); t_cvtneoph_128(); t_cvtneoph_256();
  t_cvtneps_128(); t_cvtneps_256();
  return 0;
}
#else
// the documented value of a half as float bits, in integers
static uint32_t half_ref(uint16_t x) {
  uint32_t s = (uint32_t)(x & 0x8000) << 16, e = (x >> 10) & 31, m = x & 1023, k = 0;
  if (e == 31) return s | 0x7f800000u | (m << 13) | (m ? 0x400000u : 0);
  if (e) return s | ((e + 112) << 23) | (m << 13);
  if (!m) return s;
  while (!(m & 1024)) m <<= 1, k++;
  return s | ((113 - k) << 23) | ((m & 1023) << 13);
}
static long wrong, seen;
static void expect(unsigned mode, const void *got, int n, uint32_t (*ref)(uint16_t), const uint16_t *in, int step, int off) {
  uint32_t o[8];
  memcpy(o, got, 4 * n);
  unsigned after = _mm_getcsr();
  _mm_setcsr(0x1F80);
  if (after != mode) wrong++;
  for (int i = 0; i < n; i++, seen++) wrong += o[i] != ref(in[step * i + off]);
}
static uint32_t bf_ref(uint16_t x) { return (uint32_t)x << 16; }
#define ONE(f, T, n, ref, step, off) do { _mm_setcsr(MODES[m]); T r_ = f(in); expect(MODES[m], &r_, n, ref, in, step, off); } while (0)
int main(void) {
  for (int m = 0; m < NMODES; m++)
    for (uint32_t x = 0; x < 65536; x += 16) {
      uint16_t in[16];
      for (int i = 0; i < 16; i++) in[i] = (uint16_t)(x + i);
      ONE(f_cvtneeph_128, __m128, 4, half_ref, 2, 0); ONE(f_cvtneeph_256, __m256, 8, half_ref, 2, 0);
      ONE(f_cvtneoph_128, __m128, 4, half_ref, 2, 1); ONE(f_cvtneoph_256, __m256, 8, half_ref, 2, 1);
      ONE(f_cvtneebf16_256, __m256, 8, bf_ref, 2, 0); ONE(f_cvtneobf16_256, __m256, 8, bf_ref, 2, 1);
      for (int i = 0; i < 16; i++) { // the broadcasts read one element: every value
        in[0] = (uint16_t)(x + i);
        ONE(f_bcstnesh_128, __m128, 4, half_ref, 0, 0); ONE(f_bcstnesh_256, __m256, 8, half_ref, 0, 0);
        ONE(f_bcstnebf16_128, __m128, 4, bf_ref, 0, 0); ONE(f_bcstnebf16_256, __m256, 8, bf_ref, 0, 0);
      }
    }
  printf("wrong %ld of %ld\n", wrong, seen);
  return wrong != 0;
}
#endif
