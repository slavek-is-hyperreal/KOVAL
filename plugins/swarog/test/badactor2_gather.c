// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.2: a gather or scatter whose base is one object and whose index reaches another one (offsets
// relative to a table, a relative pointer). The instruction adds numbers; the lowering writes a getelementptr on
// the base, and LLVM then assumes that the access stays inside the base's object: the store before a gather is
// deleted, the load after a scatter gets the old value. Exit 0: everything right.
#include <immintrin.h>
#include <stdio.h>
#define NI __attribute__((noinline))
static long long table[8], record[8];
static int table32[16], record32[16];

#ifdef AVX2_ONLY
NI static long long gather(long long x) {
  record[2] = x;
  __m256i r = _mm256_i64gather_epi64(table, _mm256_set1_epi64x((long long)&record[2] - (long long)table), 1);
  record[2] = 0;
  return _mm256_extract_epi64(r, 1);
}
int main(void) {
  long long g = gather(5);
  printf("gather %lld\n", g);
  return g != 5;
}
#else
NI static long long gather(long long x) {
  record[2] = x;
  __m512i r = _mm512_i64gather_epi64(_mm512_set1_epi64((long long)&record[2] - (long long)table), table, 1);
  record[2] = 0;
  return _mm_cvtsi128_si64(_mm512_castsi512_si128(r));
}
NI static int gather32(int x) {
  record32[3] = x;
  __m512i r = _mm512_i32gather_epi32(_mm512_set1_epi32((int)(&record32[3] - table32)), table32, 4);
  record32[3] = 0;
  return _mm_cvtsi128_si32(_mm512_castsi512_si128(r));
}
NI static long long scatter(long long x) {
  record[1] = 1;
  _mm512_i64scatter_epi64(table, _mm512_set1_epi64((long long)&record[1] - (long long)table), _mm512_set1_epi64(x), 1);
  return record[1];
}
int main(void) {
  long long g = gather(5), s = scatter(7);
  int h = gather32(6);
  printf("gather %lld (5), gather32 %d (6), scatter %lld (7)\n", g, h, s);
  return g != 5 || h != 6 || s != 7;
}
#endif
