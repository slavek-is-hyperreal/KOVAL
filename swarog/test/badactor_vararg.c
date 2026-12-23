// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// 256 and 512-bit vectors as variable arguments: the caller must put them where va_arg looks (in memory),
// also when the target has no register that wide. Group badactor.
#include <immintrin.h>
#include <stdarg.h>
#include <stdio.h>
#ifdef __AVX512F__
typedef __m512i V;
#define SET(i) _mm512_set1_epi32(i)
#else
typedef __m256i V;
#define SET(i) _mm256_set1_epi32(i)
#endif
__attribute__((noinline)) static int sum(int n, ...) {
  va_list l;
  int s = 0;
  va_start(l, n);
  while (n--) {
    V v = va_arg(l, V);
    int a[sizeof(V) / 4];
    __builtin_memcpy(a, &v, sizeof a);
    s = s * 10 + a[0] + a[sizeof(V) / 4 - 1];
  }
  va_end(l);
  return s;
}
// Widths mixed: a 512-bit argument after a 256-bit one starts at a multiple of 64 bytes.
__attribute__((noinline)) static int mixed(int n, ...) {
  va_list l;
  int s = 0;
  va_start(l, n);
  while (n--) {
    V v = va_arg(l, V);
    __m256i w = va_arg(l, __m256i);
    int a[sizeof(V) / 4], b[8];
    __builtin_memcpy(a, &v, sizeof a);
    __builtin_memcpy(b, &w, sizeof b);
    s = s * 10 + a[0] + a[sizeof(V) / 4 - 1];
    s = s * 10 + b[0] + b[7];
  }
  va_end(l);
  return s;
}
int main(void) {
  __m256i y2 = _mm256_set1_epi32(2), y4 = _mm256_set1_epi32(4);
  int s = sum(3, SET(1), SET(2), SET(3)), m = mixed(2, SET(1), y2, SET(3), y4);
  printf("%d %d\n", s, m);
  return s != 246 || m != 2468;
}
