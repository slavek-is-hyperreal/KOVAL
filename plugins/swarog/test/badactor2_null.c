// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.10: a gather or scatter with a null base and whole addresses in the index vector, the usual way to
// follow an array of pointers. The lowering writes getelementptr on the null pointer; where all addresses are the
// same the optimizer makes it one load or store through that pointer, takes it for an access to null, which
// cannot happen, and drops the rest of the function (it runs into the next one). Exit 0: everything right.
#define __MM_MALLOC_H
#include <immintrin.h>
#define NI __attribute__((noinline))
#ifdef __i386__
typedef int P;
#else
typedef long long P;
#endif
int printf(const char *, ...);

NI long long gather(const long long *a) {
  __m512i r = _mm512_i64gather_epi64(_mm512_set1_epi64((P)a), (void *)0, 1);
  return _mm_cvtsi128_si32(_mm512_castsi512_si128(r));
}
NI void scatter(long long *a, long long x) {
  _mm512_i64scatter_epi64((void *)0, _mm512_set1_epi64((P)a), _mm512_set1_epi64(x), 1);
}
NI int local(int x) { // the gathered object is local, its stores must stay
  int a[4] = {x, x + 1, x + 2, x + 3};
  __m512i r = _mm512_i64gather_epi64(_mm512_set1_epi64((P)&a[2]), (void *)0, 1);
  a[2] = 0;
  __asm__("" : : "r"(a) : "memory");
  return _mm_cvtsi128_si32(_mm512_castsi512_si128(r));
}
int main(void) {
  static int entered;
  if (entered++) { printf("a function ran into main\n"); return 2; }
  long long v = 5;
  int g = (int)gather(&v);
  scatter(&v, 9);
  int l = local(5);
  printf("gather %d (5), scatter %d (9), local %d (7)\n", g, (int)v, l);
  return g != 5 || v != 9 || l != 7;
}
