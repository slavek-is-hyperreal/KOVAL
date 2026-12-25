// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Random f32 FMA triples by input class, for the exact software FMA of SWARog (round to
// odd in double, and the integer helper). Usage:
//   fma_rand [n_per_class [raw_output_file]]
// For each class and each kernel it prints "<kernel>_<class> <fnv1a hash>"; with a raw
// output file it also writes every result (float bits, packed kernel then scalar kernel,
// class by class) so that tools can count differing results per class.
// Kernels: packed _mm256_fmadd_ps (8 triples per call) and scalar __builtin_fmaf.
// Oracle (-DFMA_ASM_ORACLE): fixed vfmadd231ps / vfmadd231ss forms (see fp_equiv.c for why
// the instruction form matters for NaN inputs), run on a CPU or SDE chip with FMA.
// Build with -mavx -mfma.
#include "equiv_common.h"
#include <stdlib.h>

#ifdef FMA_ASM_ORACLE
__attribute__((noinline)) static __m256 kp(__m256 a, __m256 b, __m256 c) {
  __asm__("vfmadd231ps %2, %1, %0" : "+x"(c) : "x"(a), "x"(b));
  return c;
}
__attribute__((noinline)) static float ks(float a, float b, float c) {
  __asm__("vfmadd231ss %2, %1, %0" : "+x"(c) : "x"(a), "x"(b));
  return c;
}
#else
__attribute__((noinline)) static __m256 kp(__m256 a, __m256 b, __m256 c) { return _mm256_fmadd_ps(a, b, c); }
__attribute__((noinline)) static float ks(float a, float b, float c) { return __builtin_fmaf(a, b, c); }
#endif

static float f_of(uint32_t u) { float f; memcpy(&f, &u, 4); return f; }
static uint32_t u_of(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static uint32_t sgn(void) { return (uint32_t)(rnd() & 1) << 31; }
static uint32_t mk(uint32_t s, uint32_t e, uint32_t m) { return s | (e << 23) | (m & 0x7FFFFFu); }
static const uint32_t spec[] = {0x00000000u, 0x80000000u, 0x7F800000u, 0xFF800000u, 0x7FC00000u,
                                0xFFC00001u, 0x7F800001u, 0xFFA00002u, 0x00000001u, 0x807FFFFFu,
                                0x00800000u, 0x7F7FFFFFu, 0x3F800000u, 0xBF800000u};
#define NSPEC (sizeof(spec) / sizeof(spec[0]))

// classes: one generator per class, filling one (a, b, c) triple
enum { C_RANDOM, C_NEAR, C_CANCEL, C_TIE, C_SUBNORMAL, C_OVERFLOW, C_ADDEND, C_SPECIAL, NCLASS };
static const char *const cname[NCLASS] = {"random", "near", "cancel", "tie", "subnormal",
                                          "overflow", "addend", "special"};

static void gen(int cls, uint32_t *a, uint32_t *b, uint32_t *c) {
  uint64_t r = rnd();
  switch (cls) {
  case C_RANDOM: // any bits
    *a = (uint32_t)r; *b = (uint32_t)(r >> 32); *c = (uint32_t)rnd();
    break;
  case C_NEAR: { // the addend within a few binades of the product
    uint32_t ea = 64 + (uint32_t)(r % 128), eb = 64 + (uint32_t)((r >> 8) % 128);
    *a = mk(sgn(), ea, (uint32_t)rnd()); *b = mk(sgn(), eb, (uint32_t)rnd());
    int ec = (int)ea + (int)eb - 127 + (int)((r >> 16) % 9) - 4;
    if (ec < 1) ec = 1;
    if (ec > 254) ec = 254;
    *c = mk(sgn(), (uint32_t)ec, (uint32_t)rnd());
    break;
  }
  case C_CANCEL: { // c = -(a*b rounded) +- a few ulps, or exactly
    *a = mk(sgn(), 100 + (uint32_t)(r % 56), (uint32_t)rnd());
    *b = mk(sgn(), 100 + (uint32_t)((r >> 8) % 56), (uint32_t)rnd());
    uint32_t p = u_of(-(f_of(*a) * f_of(*b)));
    uint32_t d = (uint32_t)((r >> 16) % 5);
    *c = (r >> 24) & 1 ? p + d : p - d;
    break;
  }
  case C_TIE: { // 13-bit x 12-bit odd significands: the product has 24 or 25 bits; with
                // 25 it lies exactly halfway between two floats; c decides (or keeps the tie)
    uint32_t x = (1u << 12) | (uint32_t)(r & 0xFFF) | 1u, y = (1u << 11) | (uint32_t)((r >> 12) & 0x7FF) | 1u;
    uint32_t ea = 100 + (uint32_t)((r >> 24) % 50), eb = 100 + (uint32_t)((r >> 32) % 50);
    *a = mk(sgn(), ea, x << 11); *b = mk(sgn(), eb, y << 12);
    int ep = (int)ea + (int)eb - 127; // product in [2^(ep-127), 2^(ep-125))
    uint32_t k = (uint32_t)((r >> 40) % 4);
    if (k == 0) *c = sgn(); // +-0: the tie itself (round to even)
    else if (k == 1) *c = mk(sgn(), (uint32_t)(ep - 30 - (int)((r >> 44) % 60) > 0 ? ep - 30 - (int)((r >> 44) % 60) : 0), (uint32_t)rnd());
    else if (k == 2) *c = mk(sgn(), (uint32_t)(ep - 24), 0); // one tie-unit: stays a tie or exact
    else *c = mk(sgn(), (uint32_t)(ep - 26 - (int)((r >> 44) % 3)), (uint32_t)rnd());
    break;
  }
  case C_SUBNORMAL: { // results around the denormal range, denormal inputs
    *a = mk(sgn(), 20 + (uint32_t)(r % 50), (uint32_t)rnd());
    *b = mk(sgn(), 20 + (uint32_t)((r >> 8) % 50), (uint32_t)rnd());
    uint32_t k = (uint32_t)((r >> 16) % 3);
    *c = k == 0 ? (sgn() | ((uint32_t)rnd() & 0x7FFFFFu)) : k == 1 ? mk(sgn(), (uint32_t)((r >> 20) % 4), (uint32_t)rnd())
                : u_of(-(f_of(*a) * f_of(*b))) ^ (uint32_t)((r >> 24) & 3);
    if ((r >> 30) & 1) *a = sgn() | ((uint32_t)rnd() & 0x7FFFFFu), *b = mk(sgn(), 150 + (uint32_t)((r >> 32) % 60), (uint32_t)rnd());
    break;
  }
  case C_OVERFLOW: { // products and sums near FLT_MAX
    *a = mk(sgn(), 190 + (uint32_t)(r % 10), (uint32_t)rnd());
    *b = mk(sgn(), 190 + (uint32_t)((r >> 8) % 10), (uint32_t)rnd());
    uint32_t k = (uint32_t)((r >> 16) % 3);
    *c = k == 0 ? mk(sgn(), 254, (uint32_t)rnd()) : k == 1 ? (sgn() | 0x7F7FFFFFu) : mk(sgn(), 250 + (uint32_t)((r >> 20) % 5), (uint32_t)rnd());
    if (k == 1) *a = mk(0, 127, (uint32_t)rnd() & 0xF), *b = mk(sgn(), 254, 0x7FFFF0u | (uint32_t)(r & 0xF));
    break;
  }
  case C_ADDEND: { // |c| >> |a*b|: the product only contributes sticky / rounding bits
    uint32_t ea = 60 + (uint32_t)(r % 60), eb = 60 + (uint32_t)((r >> 8) % 60);
    *a = mk(sgn(), ea, (uint32_t)rnd()); *b = mk(sgn(), eb, (uint32_t)rnd());
    int ec = (int)ea + (int)eb - 127 + 20 + (int)((r >> 16) % 40);
    *c = mk(sgn(), (uint32_t)(ec > 254 ? 254 : ec), (uint32_t)rnd() & ((r >> 24) & 1 ? 0x7FFFFFu : 0x700000u));
    break;
  }
  default: { // C_SPECIAL: specials mixed with random values
    uint32_t v[3];
    for (int i = 0; i < 3; i++) {
      uint64_t q = rnd();
      v[i] = (q & 3) == 0 ? (uint32_t)(q >> 32) : spec[(q >> 8) % NSPEC] ^ ((q & 4) ? 0x80000000u : 0);
    }
    *a = v[0]; *b = v[1]; *c = v[2];
    break;
  }
  }
}

int main(int argc, char **argv) {
  long n = argc > 1 ? atol(argv[1]) : 20000;
  FILE *raw = argc > 2 ? fopen(argv[2], "wb") : NULL;
  if (argc > 2 && !raw) { perror(argv[2]); return 2; }
  for (int cls = 0; cls < NCLASS; cls++) {
    uint64_t hp = 0xCBF29CE484222325ull, hs = hp;
    rng_state = 0x9E3779B97F4A7C15ull + (uint64_t)cls * 0x1234567ull;
    for (long it = 0; it < n; it++) {
      uint32_t va[8], vb[8], vc[8], o[8];
      for (int l = 0; l < 8; l++) gen(cls, &va[l], &vb[l], &vc[l]);
      __m256 a, b, c;
      memcpy(&a, va, 32); memcpy(&b, vb, 32); memcpy(&c, vc, 32);
      __m256 r = kp(a, b, c);
      memcpy(o, &r, 32);
      for (int k = 0; k < 8; k++) hp = fnv_u64(hp, o[k]);
      uint32_t s = u_of(ks(f_of(va[it & 7]), f_of(vb[it & 7]), f_of(vc[it & 7])));
      hs = fnv_u64(hs, s);
      if (raw && (fwrite(o, 4, 8, raw) != 8 || fwrite(&s, 4, 1, raw) != 1)) { perror("write"); return 2; }
    }
    printf("packed_%s %016llx\n", cname[cls], (unsigned long long)hp);
    printf("scalar_%s %016llx\n", cname[cls], (unsigned long long)hs);
  }
  if (raw) fclose(raw);
  return 0;
}
