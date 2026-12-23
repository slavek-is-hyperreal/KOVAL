// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Integer to floating point written by clang as uitofp/sitofp: zero stays +0 under round-down and
// 64-bit sources follow MXCSR.RC on 32-bit targets.
#include "float512_common.h"
typedef union { uint64_t q[8]; uint32_t d[16]; __m512i z; __m256i y; __m128i x; } I;
#define OP(name, in, out, fn)                                        \
  __attribute__((noinline)) static uint64_t name(const I *a, uint64_t h) { \
    out r = fn(*(const volatile in *)a);                             \
    return hbytes(h, &r, sizeof r);                                  \
  }
OP(u32ph256, __m256i, __m128h, _mm256_cvtepu32_ph)
OP(u32ph512, __m512i, __m256h, _mm512_cvtepu32_ph)
OP(u64ph512, __m512i, __m128h, _mm512_cvtepu64_ph)
OP(u32ps512, __m512i, __m512, _mm512_cvtepu32_ps)
OP(u32ps128, __m128i, __m128, _mm_cvtepu32_ps)
OP(u32pd512, __m256i, __m512d, _mm512_cvtepu32_pd)
OP(u64pd512, __m512i, __m512d, _mm512_cvtepu64_pd)
OP(u64ps512, __m512i, __m256, _mm512_cvtepu64_ps)
OP(u64ps256, __m256i, __m128, _mm256_cvtepu64_ps)
OP(s64ps512, __m512i, __m256, _mm512_cvtepi64_ps)
OP(s64pd512, __m512i, __m512d, _mm512_cvtepi64_pd)
OP(s64pd128, __m128i, __m128d, _mm_cvtepi64_pd)
OP(s64ph512, __m512i, __m128h, _mm512_cvtepi64_ph)
static const struct { const char *n; uint64_t (*f)(const I *, uint64_t); } ops[] = {
    {"u32ph256", u32ph256}, {"u32ph512", u32ph512}, {"u64ph512", u64ph512}, {"u32ps512", u32ps512},
    {"u32ps128", u32ps128}, {"u32pd512", u32pd512}, {"u64pd512", u64pd512}, {"u64ps512", u64ps512},
    {"u64ps256", u64ps256}, {"s64ps512", s64ps512}, {"s64pd512", s64pd512}, {"s64pd128", s64pd128},
    {"s64ph512", s64ph512}};
int main(void) {
  for (unsigned k = 0; k < COUNTOF(ops); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x7654321 + k;
      for (int it = 0; it < 600; it++) {
        I a;
        filli(a.q, 8);
        if (it < 8)
          for (int i = 0; i < 16; i++)
            a.d[i] = (it >> (i & 2)) & 1 ? 0 : a.d[i];
        _mm_setcsr(csr_of[m]);
        h = ops[k].f(&a, h);
        _mm_setcsr(0x1F80);
      }
      printf("%s-%s %016llx\n", ops[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
