// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The FMA intrinsics that carry an AVX-512 rounding operand: llvm.x86.avx512.vfmaddsub.{ps,pd}.512
// and llvm.x86.avx512.vfmadd.{ps.512,pd.512,f32,f64}, with operand 4 (current direction; the embedded
// roundings are in mem512_fmarc.c). Clang turns the vfmadd forms into llvm.fma for that operand, but Rust and
// hand-written IR call them, so they are reached by name (asm label). Every other FMA form is in
// fp_equiv.c; the oracle uses fixed 231 instructions for the reason given there (-DFMA_ASM_ORACLE).
#include "equiv_common.h"

#define ITERS 20000

__m512 addsub_ps(__m512, __m512, __m512, int) __asm__("llvm.x86.avx512.vfmaddsub.ps.512");
__m512d addsub_pd(__m512d, __m512d, __m512d, int) __asm__("llvm.x86.avx512.vfmaddsub.pd.512");
__m512 fmadd_ps(__m512, __m512, __m512, int) __asm__("llvm.x86.avx512.vfmadd.ps.512");
__m512d fmadd_pd(__m512d, __m512d, __m512d, int) __asm__("llvm.x86.avx512.vfmadd.pd.512");
float fmadd_f32(float, float, float, int) __asm__("llvm.x86.avx512.vfmadd.f32");
double fmadd_f64(double, double, double, int) __asm__("llvm.x86.avx512.vfmadd.f64");

#ifdef FMA_ASM_ORACLE
#define FMA(T, fn, insn) T r = c; __asm__(insn " %2, %1, %0" : "+v"(r) : "v"(a), "v"(b))
#else
#define FMA(T, fn, insn) T r = fn(a, b, c, 4)
#endif
#define OP(name, T, fn, insn)                                                                   \
  __attribute__((noinline)) static void name(const void *pa, const void *pb, const void *pc, void *o) { \
    T a, b, c;                                                                                  \
    memcpy(&a, pa, sizeof a); memcpy(&b, pb, sizeof b); memcpy(&c, pc, sizeof c);               \
    FMA(T, fn, insn);                                                                           \
    memcpy(o, &r, sizeof r);                                                                    \
  }
OP(t_addsub_ps, __m512, addsub_ps, "vfmaddsub231ps")
OP(t_addsub_pd, __m512d, addsub_pd, "vfmaddsub231pd")
OP(t_fmadd_ps, __m512, fmadd_ps, "vfmadd231ps")
OP(t_fmadd_pd, __m512d, fmadd_pd, "vfmadd231pd")
OP(t_fmadd_f32, float, fmadd_f32, "vfmadd231ss")
OP(t_fmadd_f64, double, fmadd_f64, "vfmadd231sd")

// Inputs: random bits, specials (zero, infinity, quiet and signalling NaN, denormal, largest) and
// exponents near 1 (so that the addend meets the product: cancellation and rounding).
static uint64_t gen(int dbl) {
  uint64_t r = rnd(), s = rnd();
  unsigned man = dbl ? 52 : 23, w = dbl ? 64 : 32;
  uint64_t frac = (1ull << man) - 1, inf = (dbl ? 0x7FFull : 0xFFull) << man, v;
  switch (r & 7) {
  case 0: {
    const uint64_t sp[] = {0, inf, inf | (1ull << (man - 1)), inf | 1, 1, inf - 1};
    v = sp[(r >> 8) % 6];
    break;
  }
  case 1: v = s & frac; break;
  case 2: v = s & (inf | frac); break;
  default: v = (s & frac) | (((dbl ? 1023ull : 127ull) - 4 + (r >> 8) % 8) << man); break;
  }
  return v | ((r >> 63) << (w - 1));
}

int main(void) {
  static const struct { const char *name; void (*fn)(const void *, const void *, const void *, void *); int dbl; } T[] = {
      {"vfmaddsub_ps512", t_addsub_ps, 0}, {"vfmaddsub_pd512", t_addsub_pd, 1}, {"vfmadd_ps512", t_fmadd_ps, 0},
      {"vfmadd_pd512", t_fmadd_pd, 1},     {"vfmadd_f32", t_fmadd_f32, 0},      {"vfmadd_f64", t_fmadd_f64, 1}};
  for (unsigned t = 0; t < sizeof T / sizeof T[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < ITERS; it++) {
      uint8_t v[3][64], o[64];
      for (int k = 0; k < 3; k++)
        for (int i = 0; i < 64; i += T[t].dbl ? 8 : 4) {
          uint64_t x = gen(T[t].dbl);
          memcpy(v[k] + i, &x, T[t].dbl ? 8 : 4);
        }
      memset(o, 0, sizeof o);
      T[t].fn(v[0], v[1], v[2], o);
      for (int i = 0; i < 64; i++)
        h = fnv_byte(h, o[i]);
    }
    printf("%s %016llx\n", T[t].name, (unsigned long long)h);
  }
  return 0;
}
