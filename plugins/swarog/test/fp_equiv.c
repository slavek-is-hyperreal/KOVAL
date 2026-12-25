// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Floating-point corner cases of the SWARog lowerings (fixes after stage 4):
//  * cmpps/cmppd/cmpss/cmpsd and the 256-bit vcmpps/vcmppd with every predicate
//    0..31 (SDM Vol. 2A CMPPS, Table 3-1), on NaN (quiet, signalling, negative),
//    +-0, +-inf, denormals, extremes and random bits;
//  * vcvtps2ph with every rounding immediate and with imm8 bit 2 (MXCSR.RC) under
//    all four MXCSR rounding modes (SDM Vol. 2C VCVTPS2PH, Table 1-1);
//  * FMA (fmadd/fmsub/fnmadd/fnmsub, fmaddsub/fmsubadd, packed and scalar) with
//    NaN, inf*0 and signed-zero inputs (SDM Vol. 1 14.5.2, Table 14-17).
// Each test prints "<name> <fnv1a hash>"; run-tests.sh compares the lines of the
// native oracle (SDE -hsw) with those of every lowered rung.
//
// The packed SSE/AVX compares are reached through the LLVM intrinsic itself (asm
// label): clang turns _mm_cmp_ps(a, b, k) into a generic fcmp, but other front ends
// (Rust stdarch) and hand-written IR call llvm.x86.sse.cmp.ps with k = 0..31.
//
// FMA oracle: the hardware's NaN choice depends on the instruction form the
// compiler picks (SDM Vol. 1 14.5.1: NaN priority follows the operand positions
// of 132/213/231, and LLVM commutes the multiplicands freely), so a native
// intrinsic build is not a stable reference. With -DFMA_ASM_ORACLE the oracle uses
// fixed 231 forms with x = a (multiplicand), y = b (multiplier), z = c, i.e. the
// definition "dst = (a*b) +- c" of the intrinsic: the documented semantics that the
// lowering implements. Build with -mavx -mfma -mf16c at the front end.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 20000
#endif

// ---------------------------------------------------------------- inputs ----
static const uint32_t sf32[] = {
    0x00000000u, 0x80000000u, 0x3F800000u, 0xBF800000u, 0x40000000u, 0x3F800001u,
    0x7F800000u, 0xFF800000u, 0x7FC00000u, 0xFFC00001u, 0x7F800001u, 0xFFA00002u,
    0x00000001u, 0x807FFFFFu, 0x00800000u, 0x7F7FFFFFu, 0xFF7FFFFFu, 0x34000000u};
#define NSF32 (sizeof(sf32) / sizeof(sf32[0]))
static const uint64_t sf64[] = {
    0x0000000000000000ull, 0x8000000000000000ull, 0x3FF0000000000000ull, 0xBFF0000000000000ull,
    0x4000000000000000ull, 0x3FF0000000000001ull, 0x7FF0000000000000ull, 0xFFF0000000000000ull,
    0x7FF8000000000000ull, 0xFFF8000000000001ull, 0x7FF0000000000001ull, 0xFFF4000000000002ull,
    0x0000000000000001ull, 0x800FFFFFFFFFFFFFull, 0x0010000000000000ull, 0x7FEFFFFFFFFFFFFFull,
    0xFFEFFFFFFFFFFFFFull, 0x3CB0000000000000ull};
#define NSF64 (sizeof(sf64) / sizeof(sf64[0]))

// random float bits with plenty of special exponents
static uint32_t gen32(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: return sf32[(r >> 8) % NSF32];
  case 1: return (uint32_t)(r >> 32) | 0x7F800000u; // inf / NaN, random sign / payload
  case 2: return (uint32_t)(r >> 32) & 0x807FFFFFu; // denormal / zero
  default: return (uint32_t)(r >> 32);
  }
}
static uint64_t gen64f(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: return sf64[(r >> 8) % NSF64];
  case 1: return rnd() | 0x7FF0000000000000ull;
  case 2: return rnd() & 0x800FFFFFFFFFFFFFull;
  default: return rnd();
  }
}

typedef void (*tfn)(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o);

// ---------------------------------------------------------------- compares ---
__m128 swarog_cmpps(__m128, __m128, char) __asm__("llvm.x86.sse.cmp.ps");
__m128d swarog_cmppd(__m128d, __m128d, char) __asm__("llvm.x86.sse2.cmp.pd");
__m256 swarog_cmpps256(__m256, __m256, char) __asm__("llvm.x86.avx.cmp.ps.256");
__m256d swarog_cmppd256(__m256d, __m256d, char) __asm__("llvm.x86.avx.cmp.pd.256");

#define LPS(p) _mm_loadu_ps((const float *)(p))
#define LPD(p) _mm_loadu_pd((const double *)(p))
#define LPS8(p) _mm256_loadu_ps((const float *)(p))
#define LPD4(p) _mm256_loadu_pd((const double *)(p))
#define CMPK(k)                                                                                  \
  static void cmp_ps_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {    \
    (void)c; _mm_storeu_ps((float *)o, swarog_cmpps(LPS(a), LPS(b), k));                         \
  }                                                                                              \
  static void cmp_pd_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {    \
    (void)c; _mm_storeu_pd((double *)o, swarog_cmppd(LPD(a), LPD(b), k));                        \
  }                                                                                              \
  static void cmp_ss_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {    \
    (void)c; _mm_storeu_ps((float *)o, _mm_cmp_ss(LPS(a), LPS(b), k));                           \
  }                                                                                              \
  static void cmp_sd_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {    \
    (void)c; _mm_storeu_pd((double *)o, _mm_cmp_sd(LPD(a), LPD(b), k));                          \
  }                                                                                              \
  static void cmp_ps256_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) { \
    (void)c; _mm256_storeu_ps((float *)o, swarog_cmpps256(LPS8(a), LPS8(b), k));                 \
  }                                                                                              \
  static void cmp_pd256_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) { \
    (void)c; _mm256_storeu_pd((double *)o, swarog_cmppd256(LPD4(a), LPD4(b), k));                \
  }
#define CMP8(b) CMPK(b##0) CMPK(b##1) CMPK(b##2) CMPK(b##3) CMPK(b##4) CMPK(b##5) CMPK(b##6) CMPK(b##7)
CMPK(0) CMPK(1) CMPK(2) CMPK(3) CMPK(4) CMPK(5) CMPK(6) CMPK(7) CMPK(8) CMPK(9)
CMP8(1) CMPK(18) CMPK(19) CMP8(2) CMPK(28) CMPK(29) CMPK(30) CMPK(31)

// ---------------------------------------------------------------- vcvtps2ph --
#define CVTK(k)                                                                                  \
  static void cvtph_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {     \
    (void)b; (void)c; _mm_storeu_si128((__m128i *)o, _mm_cvtps_ph(LPS(a), k));                   \
  }                                                                                              \
  static void cvtph256_##k(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {  \
    (void)b; (void)c; _mm_storeu_si128((__m128i *)o, _mm256_cvtps_ph(LPS8(a), k));               \
  }
#ifndef FP_NO_PH // (-DFP_NO_PH: only to show the other families failing with an old plugin)
CVTK(0) CVTK(1) CVTK(2) CVTK(3) CVTK(4) CVTK(5) CVTK(7) CVTK(9) CVTK(12) CVTK(255)
#endif

// ---------------------------------------------------------------- FMA --------
// F(name, type, load, store, intrinsic expression, oracle asm mnemonic)
#ifdef FMA_ASM_ORACLE
// 231 form: z (dest) = x*y +- z with x = a (2nd operand), y = b (3rd operand), z = c
#define FMA_IMPL(T, expr, insn) \
  T r = c_; __asm__(insn " %2, %1, %0" : "+x"(r) : "x"(a_), "x"(b_)); return r;
#define FMA_SCALAR(T, expr, insn, move) \
  T r = c_; __asm__(insn " %2, %1, %0" : "+x"(r) : "x"(a_), "x"(b_)); return move(a_, r);
#else
#define FMA_IMPL(T, expr, insn) return expr;
#define FMA_SCALAR(T, expr, insn, move) return expr;
#endif
#define FMAF(name, T, LD, ST, expr, insn)                                                        \
  __attribute__((noinline)) static T name##_k(T a_, T b_, T c_) { FMA_IMPL(T, expr, insn) }       \
  static void name(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {          \
    ST(o, name##_k(LD(a), LD(b), LD(c)));                                                        \
  }
#define FMAS(name, T, LD, ST, expr, insn, move)                                                  \
  __attribute__((noinline)) static T name##_k(T a_, T b_, T c_) { FMA_SCALAR(T, expr, insn, move) } \
  static void name(const uint8_t *a, const uint8_t *b, const uint8_t *c, uint8_t *o) {          \
    ST(o, name##_k(LD(a), LD(b), LD(c)));                                                        \
  }
#define SPS(o, v) _mm_storeu_ps((float *)(o), v)
#define SPD(o, v) _mm_storeu_pd((double *)(o), v)
#define SPS8(o, v) _mm256_storeu_ps((float *)(o), v)
#define SPD4(o, v) _mm256_storeu_pd((double *)(o), v)
FMAF(fmadd_ps, __m128, LPS, SPS, _mm_fmadd_ps(a_, b_, c_), "vfmadd231ps")
FMAF(fmsub_ps, __m128, LPS, SPS, _mm_fmsub_ps(a_, b_, c_), "vfmsub231ps")
FMAF(fnmadd_ps, __m128, LPS, SPS, _mm_fnmadd_ps(a_, b_, c_), "vfnmadd231ps")
FMAF(fnmsub_ps, __m128, LPS, SPS, _mm_fnmsub_ps(a_, b_, c_), "vfnmsub231ps")
FMAF(fmaddsub_ps, __m128, LPS, SPS, _mm_fmaddsub_ps(a_, b_, c_), "vfmaddsub231ps")
FMAF(fmsubadd_ps, __m128, LPS, SPS, _mm_fmsubadd_ps(a_, b_, c_), "vfmsubadd231ps")
FMAF(fmadd_pd, __m128d, LPD, SPD, _mm_fmadd_pd(a_, b_, c_), "vfmadd231pd")
FMAF(fmsub_pd, __m128d, LPD, SPD, _mm_fmsub_pd(a_, b_, c_), "vfmsub231pd")
FMAF(fnmadd_pd, __m128d, LPD, SPD, _mm_fnmadd_pd(a_, b_, c_), "vfnmadd231pd")
FMAF(fnmsub_pd, __m128d, LPD, SPD, _mm_fnmsub_pd(a_, b_, c_), "vfnmsub231pd")
FMAF(fmaddsub_pd, __m128d, LPD, SPD, _mm_fmaddsub_pd(a_, b_, c_), "vfmaddsub231pd")
FMAF(fmsubadd_pd, __m128d, LPD, SPD, _mm_fmsubadd_pd(a_, b_, c_), "vfmsubadd231pd")
FMAF(fmadd_ps256, __m256, LPS8, SPS8, _mm256_fmadd_ps(a_, b_, c_), "vfmadd231ps")
FMAF(fnmsub_ps256, __m256, LPS8, SPS8, _mm256_fnmsub_ps(a_, b_, c_), "vfnmsub231ps")
FMAF(fmsubadd_ps256, __m256, LPS8, SPS8, _mm256_fmsubadd_ps(a_, b_, c_), "vfmsubadd231ps")
FMAF(fnmadd_pd256, __m256d, LPD4, SPD4, _mm256_fnmadd_pd(a_, b_, c_), "vfnmadd231pd")
FMAF(fmaddsub_pd256, __m256d, LPD4, SPD4, _mm256_fmaddsub_pd(a_, b_, c_), "vfmaddsub231pd")
FMAF(contract_ps, __m128, LPS, SPS, a_ * b_ + c_, "vfmadd231ps")
FMAS(fmadd_ss, __m128, LPS, SPS, _mm_fmadd_ss(a_, b_, c_), "vfmadd231ss", _mm_move_ss)
FMAS(fnmadd_ss, __m128, LPS, SPS, _mm_fnmadd_ss(a_, b_, c_), "vfnmadd231ss", _mm_move_ss)
FMAS(fmsub_sd, __m128d, LPD, SPD, _mm_fmsub_sd(a_, b_, c_), "vfmsub231sd", _mm_move_sd)
FMAS(fnmsub_sd, __m128d, LPD, SPD, _mm_fnmsub_sd(a_, b_, c_), "vfnmsub231sd", _mm_move_sd)

// ---------------------------------------------------------------- tests -------
enum Kind { K_F32 = 1, K_F64 = 2, K_PH = 3, K_FMA32 = 4, K_FMA64 = 5 };
struct Test {
  const char *name;
  tfn fn;
  int kind;
  int csr; // run under every MXCSR rounding mode
};
#define CT(k)                                                                                    \
  {"cmp_ps_" #k, cmp_ps_##k, K_F32, 0}, {"cmp_pd_" #k, cmp_pd_##k, K_F64, 0},                    \
  {"cmp_ss_" #k, cmp_ss_##k, K_F32, 0}, {"cmp_sd_" #k, cmp_sd_##k, K_F64, 0},                    \
  {"cmp_ps256_" #k, cmp_ps256_##k, K_F32, 0}, {"cmp_pd256_" #k, cmp_pd256_##k, K_F64, 0},
#define CT8(b) CT(b##0) CT(b##1) CT(b##2) CT(b##3) CT(b##4) CT(b##5) CT(b##6) CT(b##7)
#define VT(k) {"cvtps2ph_" #k, cvtph_##k, K_PH, 1}, {"cvtps2ph256_" #k, cvtph256_##k, K_PH, 1},
static const struct Test tests[] = {
    CT(0) CT(1) CT(2) CT(3) CT(4) CT(5) CT(6) CT(7) CT(8) CT(9)
    CT8(1) CT(18) CT(19) CT8(2) CT(28) CT(29) CT(30) CT(31)
#ifndef FP_NO_PH
    VT(0) VT(1) VT(2) VT(3) VT(4) VT(5) VT(7) VT(9) VT(12) VT(255)
#endif
#define FT(n, k) {#n, n, k, 0},
    FT(fmadd_ps, K_FMA32) FT(fmsub_ps, K_FMA32) FT(fnmadd_ps, K_FMA32) FT(fnmsub_ps, K_FMA32)
    FT(fmaddsub_ps, K_FMA32) FT(fmsubadd_ps, K_FMA32) FT(fmadd_pd, K_FMA64) FT(fmsub_pd, K_FMA64)
    FT(fnmadd_pd, K_FMA64) FT(fnmsub_pd, K_FMA64) FT(fmaddsub_pd, K_FMA64) FT(fmsubadd_pd, K_FMA64)
    FT(fmadd_ps256, K_FMA32) FT(fnmsub_ps256, K_FMA32) FT(fmsubadd_ps256, K_FMA32)
    FT(fnmadd_pd256, K_FMA64) FT(fmaddsub_pd256, K_FMA64) FT(contract_ps, K_FMA32)
    FT(fmadd_ss, K_FMA32) FT(fnmadd_ss, K_FMA32) FT(fmsub_sd, K_FMA64) FT(fnmsub_sd, K_FMA64)
};
#define NTESTS (sizeof(tests) / sizeof(tests[0]))

// half-precision rounding corners (as float bits): ties, just below/above ties,
// overflow boundary, smallest denormal and its half, NaN payloads
static const uint32_t ph32[] = {
    0x3F801000u, 0x3F803000u, 0x3F800FFFu, 0x3F801001u, 0x477FE000u, 0x477FF000u,
    0x477FEFFFu, 0x477FF001u, 0x47800000u, 0x33800000u, 0x33000000u, 0x33000001u,
    0x32FFFFFFu, 0x38800000u, 0x387FC000u, 0x387FE000u, 0x7FC01234u, 0x7F801234u,
    0xFFFFFFFFu, 0x7FFFE000u, 0x3EAAAAABu, 0xC0490FDBu};
#define NPH32 (sizeof(ph32) / sizeof(ph32[0]))

static uint64_t run_test(const struct Test *t) {
  uint64_t h = 0xCBF29CE484222325ull;
  uint8_t a[32], b[32], c[32], o[32];
  // phase 1: special x special, lane-wise pairs
  if (t->kind == K_FMA32 || t->kind == K_FMA64) {
    // (no pair phase: the triple phase below covers it)
  } else if (t->kind == K_F32 || t->kind == K_PH) {
    const uint32_t *L = t->kind == K_PH ? ph32 : sf32;
    unsigned NL = t->kind == K_PH ? NPH32 : NSF32;
    for (unsigned i = 0; i < NL; i++)
      for (unsigned j = 0; j < NSF32; j++) {
        uint32_t va[8], vb[8], vc[8];
        for (int l = 0; l < 8; l++) {
          va[l] = (l & 1) ? sf32[j] : L[i];
          vb[l] = (l & 1) ? L[i] : sf32[j];
          vc[l] = gen32();
        }
        if (t->kind == K_PH) // both signs of the corner value
          for (int l = 0; l < 8; l++)
            va[l] = (l & 2) ? (L[i] ^ 0x80000000u) : va[l];
        memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
        memset(o, 0, 32);
        t->fn(a, b, c, o);
        for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
      }
  } else {
    for (unsigned i = 0; i < NSF64; i++)
      for (unsigned j = 0; j < NSF64; j++) {
        uint64_t va[4], vb[4], vc[4];
        for (int l = 0; l < 4; l++) {
          va[l] = (l & 1) ? sf64[j] : sf64[i];
          vb[l] = (l & 1) ? sf64[i] : sf64[j];
          vc[l] = gen64f();
        }
        memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
        memset(o, 0, 32);
        t->fn(a, b, c, o);
        for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
      }
  }
  // FMA: every (a, b, c) triple of special values, in every lane position
  if (t->kind == K_FMA32) {
    unsigned n = NSF32 * NSF32 * NSF32;
    for (unsigned base = 0; base < n; base++) {
      uint32_t va[8], vb[8], vc[8];
      for (int l = 0; l < 8; l++) {
        unsigned x = (base + (unsigned)l * 97u) % n;
        va[l] = sf32[x % NSF32]; vb[l] = sf32[(x / NSF32) % NSF32]; vc[l] = sf32[x / (NSF32 * NSF32)];
      }
      memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
      memset(o, 0, 32);
      t->fn(a, b, c, o);
      for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
    }
  } else if (t->kind == K_FMA64) {
    unsigned n = NSF64 * NSF64 * NSF64;
    for (unsigned base = 0; base < n; base++) {
      uint64_t va[4], vb[4], vc[4];
      for (int l = 0; l < 4; l++) {
        unsigned x = (base + (unsigned)l * 97u) % n;
        va[l] = sf64[x % NSF64]; vb[l] = sf64[(x / NSF64) % NSF64]; vc[l] = sf64[x / (NSF64 * NSF64)];
      }
      memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
      memset(o, 0, 32);
      t->fn(a, b, c, o);
      for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
    }
  }
  // FMA rounding stress: products near the addend (cancellation), near-ties, results in
  // the denormal range and near overflow; the exact value has far more bits than the result
  if (t->kind == K_FMA32 || t->kind == K_FMA64) {
    for (int it = 0; it < ITERS; it++) {
      int mode = it % 5; // 4: the product is exactly halfway between two results and c is
                         // shifted out completely: only its sticky bit decides the rounding direction
      if (t->kind == K_FMA32) {
        uint32_t va[8], vb[8], vc[8];
        for (int l = 0; l < 8; l++) {
          uint32_t ea = mode == 2 ? 30 + (uint32_t)(rnd() % 40) : mode == 3 ? 180 + (uint32_t)(rnd() % 20) : 120 + (uint32_t)(rnd() % 14);
          uint32_t eb = mode == 2 ? 30 + (uint32_t)(rnd() % 40) : 120 + (uint32_t)(rnd() % 14);
          va[l] = (uint32_t)(rnd() & 0x807FFFFFu) | (ea << 23);
          vb[l] = (uint32_t)(rnd() & 0x807FFFFFu) | (eb << 23);
          float pa, pb, pc; uint32_t uc;
          memcpy(&pa, &va[l], 4); memcpy(&pb, &vb[l], 4);
          pc = -(pa * pb);
          memcpy(&uc, &pc, 4);
          if (mode == 1) uc ^= (uint32_t)(rnd() & 7);          // near-cancellation
          else if (mode == 0) uc = (uc & 0xFF800000u) - (24u << 23) + (uint32_t)(rnd() & 0x7FFFFF); // tail below the lsb
          vc[l] = uc;
          if (mode == 4) { // (1+2^-12)^2 = 1 + 2^-11 + 2^-24: a tie at float precision
            uint32_t e1 = 150 + (uint32_t)(rnd() % 20), e2 = 150 + (uint32_t)(rnd() % 20);
            va[l] = (uint32_t)(rnd() & 0x80000000u) | (e1 << 23) | 0x800u;
            vb[l] = (uint32_t)(rnd() & 0x80000000u) | (e2 << 23) | 0x800u;
            vc[l] = (uint32_t)(rnd() & 0x807FFFFFu) | ((e1 + e2 - 127 - 130 - (uint32_t)(rnd() % 40)) << 23);
          }
          if (mode == 2 && (it / 5) % 2 && (l & 1)) {
            // a tie on the denormal grid: a*b = 2^-75(1+2^-16) * 2^-75(1-2^-16) = 2^-150 - 2^-182 and
            // c = k*2^-149 with 2^21 <= k < 2^23: in double the sum rounds to c +- 2^-150, a midpoint
            // of two denormal floats, while the exact value is not one
            va[l] = (uint32_t)(rnd() & 0x80000000u) | (52u << 23) | 0x80u;
            vb[l] = (uint32_t)(rnd() & 0x80000000u) | (51u << 23) | 0x7FFF00u;
            vc[l] = (uint32_t)(rnd() & 0x80000000u) | (0x200001u + ((uint32_t)rnd() & 0x5FFFFEu));
          }
        }
        memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
      } else {
        uint64_t va[4], vb[4], vc[4];
        for (int l = 0; l < 4; l++) {
          uint64_t ea = mode == 2 ? 200 + rnd() % 400 : mode == 3 ? 1500 + rnd() % 30 : 1016 + rnd() % 14;
          uint64_t eb = mode == 2 ? 200 + rnd() % 400 : 1016 + rnd() % 14;
          va[l] = (rnd() & 0x800FFFFFFFFFFFFFull) | (ea << 52);
          vb[l] = (rnd() & 0x800FFFFFFFFFFFFFull) | (eb << 52);
          double pa, pb, pc; uint64_t uc;
          memcpy(&pa, &va[l], 8); memcpy(&pb, &vb[l], 8);
          pc = -(pa * pb);
          memcpy(&uc, &pc, 8);
          if (mode == 1) uc ^= rnd() & 7;
          else if (mode == 0) uc = (uc & 0xFFF0000000000000ull) - (53ull << 52) + (rnd() & 0xFFFFFFFFFFFFFull);
          vc[l] = uc;
          if (mode == 4) { // (1+2^-26)(1+2^-27) = 1 + 2^-26 + 2^-27 + 2^-53: a tie at double precision
            uint64_t e1 = 1000 + rnd() % 200, e2 = 1000 + rnd() % 200;
            va[l] = (rnd() & 0x8000000000000000ull) | (e1 << 52) | (1ull << 26);
            vb[l] = (rnd() & 0x8000000000000000ull) | (e2 << 52) | (1ull << 25);
            vc[l] = (rnd() & 0x800FFFFFFFFFFFFFull) | ((e1 + e2 - 1023 - 130 - rnd() % 100) << 52);
          }
        }
        memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
      }
      memset(o, 0, 32);
      t->fn(a, b, c, o);
      for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
    }
  }
  // phase 2: random
  for (int it = 0; it < ITERS; it++) {
    if (t->kind == K_F64 || t->kind == K_FMA64) {
      uint64_t va[4], vb[4], vc[4];
      for (int l = 0; l < 4; l++) { va[l] = gen64f(); vb[l] = gen64f(); vc[l] = gen64f(); }
      if (it & 1) for (int l = 0; l < 4; l++) vb[l] = va[l]; // equal operands
      memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
    } else {
      uint32_t va[8], vb[8], vc[8];
      for (int l = 0; l < 8; l++) { va[l] = gen32(); vb[l] = gen32(); vc[l] = gen32(); }
      if (t->kind == K_F32 && (it & 1)) for (int l = 0; l < 8; l++) vb[l] = va[l];
      memcpy(a, va, 32); memcpy(b, vb, 32); memcpy(c, vc, 32);
    }
    memset(o, 0, 32);
    t->fn(a, b, c, o);
    for (int k = 0; k < 32; k++) h = fnv_byte(h, o[k]);
  }
  return h;
}

int main(void) {
  unsigned csr0 = _mm_getcsr();
  for (unsigned ti = 0; ti < NTESTS; ti++) {
    const struct Test *t = &tests[ti];
    int nmodes = t->csr ? 4 : 1;
    for (int m = 0; m < nmodes; m++) {
      rng_state = 0x9E3779B97F4A7C15ull + ti * 0x1234567ull + (uint64_t)m;
      if (t->csr)
        _mm_setcsr((csr0 & ~0x6000u) | ((unsigned)m << 13));
      uint64_t h = run_test(t);
      _mm_setcsr(csr0);
      if (t->csr)
        printf("%s_rc%d %016llx\n", t->name, m, (unsigned long long)h);
      else
        printf("%s %016llx\n", t->name, (unsigned long long)h);
    }
  }
  return 0;
}
