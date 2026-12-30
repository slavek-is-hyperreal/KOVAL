// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 4.5: a half division whose operands are known zeros in some lanes (here the upper half after
// _mm512_zextph256_ph512). 0 / 0 must be a NaN; on a target without F16C the lane becomes 0 (or -0), from -O1 up.
// The lowering is right; the code generator of LLVM 18, 19 and 23 folds the float 0 / 0 of these lanes and the integer
// rounding after it wrongly (the same vectors in plain IR show it). Exit 0: every such lane is a NaN.
#include <immintrin.h>
#include <stdio.h>
#define NI __attribute__((noinline))
typedef unsigned short u16;
NI __m512h same(__m256h y) { __m512h x = _mm512_zextph256_ph512(y); return _mm512_div_ph(x, x); }
NI __m512h fixed(__m256h y) { __m512h x = _mm512_zextph256_ph512(y); return _mm512_div_round_ph(x, x, _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC); }
NI __m512h two(__m256h y, __m256h w) { return _mm512_div_ph(_mm512_zextph256_ph512(y), _mm512_zextph256_ph512(w)); }
NI __m256h narrow(__m128h y) { __m256h x = _mm256_zextph128_ph256(y); return _mm256_div_ph(x, x); }
static int bad;
static void look(const char *name, const void *p, int from, int to) {
  const u16 *u = p;
  for (int i = from; i < to; i++)
    if ((u[i] & 0x7fff) <= 0x7c00) { printf("%s: 0/0 in lane %d gives %04x\n", name, i, u[i]); bad++; return; }
}
int main(void) {
  __m256h three = _mm256_set1_ph(3);
  __m512h r = same(three); look("_mm512_div_ph(x, x)", &r, 16, 32);
  r = fixed(three); look("_mm512_div_round_ph(x, x)", &r, 16, 32);
  r = two(three, three); look("_mm512_div_ph(x, y)", &r, 16, 32);
  __m256h q = narrow(_mm_set1_ph(3)); look("_mm256_div_ph(x, x)", &q, 8, 16);
  printf("wrong: %d\n", bad);
  return bad != 0;
}
