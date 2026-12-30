// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 4.4: unsigned 32-bit integers to half. LLVM 18 and 19 turn uitofp <8 x i32> to half into a sequence that
// gives a NaN for every number below 2^31 on a target with AVX and F16C and without AVX2 (Ivy Bridge). SWARog
// writes these casts itself only where they come from an intrinsic; a loop the vectorizer made, a vector cast in C,
// and _mm256_cvtepu32_ph under -frounding-math or -ffp-model=strict (a constrained cast) keep them.
// Under the strict flags a zero also becomes -0 when MXCSR rounds down (targets with F16C).
// Native AVX512-FP16 code is right. Exit 0: every value right.
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
#define NI __attribute__((noinline))
#define N 32
typedef unsigned short u16;
typedef unsigned U8 __attribute__((vector_size(32)));
typedef _Float16 H8 __attribute__((vector_size(16)));
NI static void loop(_Float16 *restrict d, const unsigned *restrict s, int n) { for (int i = 0; i < n; i++) d[i] = (_Float16)s[i]; }
NI static void cast(H8 *d, const U8 *s, int n) { for (int i = 0; i < n / 8; i++) d[i] = __builtin_convertvector(s[i], H8); }
NI static void intrinsic(__m128h *d, const __m256i *s, int n) { for (int i = 0; i < n / 8; i++) d[i] = _mm256_cvtepu32_ph(s[i]); }
int main(void) {
  static const unsigned v[8] = {0, 1, 2, 100, 2048, 65504, 1u << 30, 0xffffffffu};
  static const u16 up[8] = {0, 0x3c00, 0x4000, 0x5640, 0x6800, 0x7bff, 0x7c00, 0x7c00}, down[8] = {0, 0x3c00, 0x4000, 0x5640, 0x6800, 0x7bff, 0x7bff, 0x7bff};
  static const char *const name[4] = {"loop", "vector cast", "_mm256_cvtepu32_ph", "_mm256_cvtepu32_ph rounding down"};
  _Alignas(64) unsigned s[N];
  _Alignas(64) u16 r[4][N];
  int bad = 0;
  for (int i = 0; i < N; i++) s[i] = v[i % 8];
  loop((_Float16 *)r[0], s, N);
  cast((H8 *)r[1], (const U8 *)s, N);
  intrinsic((__m128h *)r[2], (const __m256i *)s, N);
  _MM_SET_ROUNDING_MODE(_MM_ROUND_DOWN);
  intrinsic((__m128h *)r[3], (const __m256i *)s, N);
  _MM_SET_ROUNDING_MODE(_MM_ROUND_NEAREST);
  for (int k = 0; k < 4; k++)
    for (int i = 0; i < 8; i++)
      if (r[k][i] != (k == 3 ? down : up)[i]) { printf("%s of %u: got %04x, expected %04x\n", name[k], v[i], r[k][i], (k == 3 ? down : up)[i]); bad++; break; }
  printf("wrong: %d\n", bad);
  return bad != 0;
}
