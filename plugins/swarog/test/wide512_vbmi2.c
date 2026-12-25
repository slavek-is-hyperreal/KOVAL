// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Compress and expand of bytes and words (AVX512-VBMI2): every mask of up to 16 bits; for
// 32 and 64 elements single bits, runs, their complements and random masks of all densities.
// The memory forms are generic IR for the pass; they are here to show that they still work.
#include "wide512_common.h"

// pa: source, pc: passthru, k: mask
#define CE(name, T, M, SUF, OPN)                                                        \
  OP(name) {                                                                            \
    LOAD(T, a, pa); LOAD(T, p, pc); (void)pb;                                           \
    T r = SUF##_mask_##OPN(p, (M)k, a); STORE(r);                                       \
  }                                                                                     \
  OP(name##_z) {                                                                        \
    LOAD(T, a, pa); (void)pb; (void)pc;                                                 \
    T r = SUF##_maskz_##OPN((M)k, a); STORE(r);                                         \
  }
// memory forms: compress store over a filled buffer; expand load of the selected elements
#define MEM(shape, T, M, SUF, E)                                                        \
  OP(cstore_##shape) {                                                                  \
    LOAD(T, a, pa); (void)pb; (void)pc;                                                 \
    SUF##_mask_compressstoreu_##E(o, (M)k, a);                                          \
  }                                                                                     \
  OP(eload_##shape) {                                                                   \
    LOAD(T, p, pc); (void)pa;                                                           \
    T r = SUF##_mask_expandloadu_##E(p, (M)k, pb); STORE(r);                            \
  }
#define SHAPE(shape, T, M, SUF, E)                                                      \
  CE(compress_##shape, T, M, SUF, compress_##E)                                         \
  CE(expand_##shape, T, M, SUF, expand_##E)                                             \
  MEM(shape, T, M, SUF, E)
SHAPE(b128, __m128i, __mmask16, _mm, epi8)
SHAPE(b256, __m256i, __mmask32, _mm256, epi8)
SHAPE(b512, __m512i, __mmask64, _mm512, epi8)
SHAPE(w128, __m128i, __mmask8, _mm, epi16)
SHAPE(w256, __m256i, __mmask16, _mm256, epi16)
SHAPE(w512, __m512i, __mmask32, _mm512, epi16)

#define R(s, n, w)                                                                      \
  {{"compress_" #s, compress_##s}, n, w}, {{"compress_" #s "_z", compress_##s##_z}, n, w}, \
  {{"expand_" #s, expand_##s}, n, w}, {{"expand_" #s "_z", expand_##s##_z}, n, w},      \
  {{"cstore_" #s, cstore_##s}, n, w}, {{"eload_" #s, eload_##s}, n, w}
static const struct { struct op op; int n, w; } OPS[] = { // elements, bytes of one
    R(b128, 16, 1), R(b256, 32, 1), R(b512, 64, 1), R(w128, 8, 2), R(w256, 16, 2), R(w512, 32, 2)};

static uint64_t mask_of(int n, uint32_t i) {
  uint64_t all = n == 64 ? ~0ull : (1ull << n) - 1, k;
  if (n <= 16)
    return i & all;
  uint32_t lo = rnd() % n, len = rnd() % (n + 1);
  switch (i % 8) {
  case 0: k = 1ull << (i / 8 % n); break;                      // one bit
  case 1: k = ~(1ull << (i / 8 % n)); break;                   // all but one
  case 2: k = (len >= 64 ? ~0ull : (1ull << len) - 1) << lo; break; // a run
  case 3: k = ~((len >= 64 ? ~0ull : (1ull << len) - 1) << lo); break;
  case 4: k = rnd() & rnd() & rnd(); break;                    // sparse
  case 5: k = rnd() | rnd() | rnd(); break;                    // dense
  case 6: k = i / 8 % 4 == 0 ? 0 : i / 8 % 4 == 1 ? ~0ull : i / 8 % 4 == 2 ? 0x5555555555555555ull : 0xaaaaaaaaaaaaaaaaull; break;
  default: k = rnd();
  }
  return k & all;
}

int main(void) {
  for (unsigned t = 0; t < sizeof OPS / sizeof OPS[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    int n = OPS[t].n;
    uint8_t a[64], c[64];
    uint32_t count = n == 16 ? 65536 : n == 8 ? 1024 : 20000;
    for (uint32_t i = 0; i < count; i++) {
      if (i % 64 == 0) {
        fill_random(a);
        fill_random(c);
      }
      uint8_t o[64], b[64];
      memset(o, 0x5a, sizeof o); // what a compress store leaves alone
      uint64_t k = mask_of(n, i);
      // the selected elements lie at the end of b, b + 64 - size on
      int size = 0;
      for (uint64_t m = k; m; m &= m - 1)
        size += OPS[t].w;
      fill_random(b);
      OPS[t].op.fn(a, b + 64 - size, c, k, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", OPS[t].op.name, (unsigned long long)h);
  }
  return 0;
}
