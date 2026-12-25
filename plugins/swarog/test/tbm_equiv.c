// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 3: TBM (AMD Trailing Bit Manipulation) equivalence.
//
// Intel SDE has no TBM: it does not decode the XOP-encoded instructions (8F /9),
// on any chip, so there is no native oracle. The oracle here is a reference
// implementation written straight from the AMD64 APM vol. 3 (TBM chapter)
// pseudocode, built WITHOUT the TBM intrinsics (-DTBM_ORACLE, no -mtbm):
//   * the oracle build prints the reference results;
//   * the rung build (-mtbm, lowered by SWARog) prints the intrinsic results;
//   * the two must be identical for every line.
// The reference is anchored twice: (1) published constants below (hand-computed
// from the APM definitions), and (2) in the oracle build, the field rule of the
// reference BEXTR is compared with the real BMI1 BEXTR instruction (SDE -hsw),
// which extracts the same field from the same control layout. The line
// "ref_matches_bmi1_bextr" is 1 in the oracle (hardware compared) and, in the
// rungs, 1 when the lowering equals the reference.
#include "equiv_common.h"
#include <x86intrin.h>

#ifndef BW
#define BW 32
#endif
#ifndef ITERS
#define ITERS 20000
#endif
#define NOINLINE __attribute__((noinline))
#define BASE 0xCBF29CE484222325ull
static void out(const char *name, uint64_t h) { printf("%s %016llx\n", name, (unsigned long long)h); }

// ---- reference (APM vol. 3, BEXTR immediate form), bit by bit ----------------------
// start = imm[7:0], len = imm[15:8]; result bit i = src bit (start + i) for
// i < len and start + i < width, else 0. imm[31:16] are not used.
static NOINLINE uint64_t ref_bextr(uint64_t src, unsigned imm, unsigned width) {
  unsigned start = imm & 0xFF, len = (imm >> 8) & 0xFF;
  uint64_t r = 0;
  for (unsigned i = 0; i < len && i < width; i++)
    if (start + i < width && ((src >> (start + i)) & 1))
      r |= 1ull << i;
  return r;
}
// the other TBM instructions, straight from their APM definitions
#define M32 0xFFFFFFFFull
static uint64_t ref_blcfill(uint64_t x, uint64_t m) { return (x & (x + 1)) & m; }
static uint64_t ref_blci(uint64_t x, uint64_t m) { return (x | ~(x + 1)) & m; }
static uint64_t ref_blcic(uint64_t x, uint64_t m) { return (~x & (x + 1)) & m; }
static uint64_t ref_blcmsk(uint64_t x, uint64_t m) { return (x ^ (x + 1)) & m; }
static uint64_t ref_blcs(uint64_t x, uint64_t m) { return (x | (x + 1)) & m; }
static uint64_t ref_blsfill(uint64_t x, uint64_t m) { return (x | (x - 1)) & m; }
static uint64_t ref_blsic(uint64_t x, uint64_t m) { return (~x | (x - 1)) & m; }
static uint64_t ref_t1mskc(uint64_t x, uint64_t m) { return (~x | (x + 1)) & m; }
static uint64_t ref_tzmsk(uint64_t x, uint64_t m) { return (~x & (x - 1)) & m; }

static uint64_t srcs32[] __attribute__((unused)) = {0, 0xFFFFFFFFull, 1, 0x80000000ull, 0x7FFFFFFFull, 0xDEADBEEFull,
                            0x55555555ull, 0xAAAAAAAAull, 0x12345678ull, 0xFFFF0000ull};
static uint64_t srcs64[] __attribute__((unused)) = {0, ~0ull, 1, 1ull << 63, ~0ull >> 1, 0xDEADBEEFCAFEF00Dull,
                            0x5555555555555555ull, 0xAAAAAAAAAAAAAAAAull, 0x0123456789ABCDEFull,
                            0xFFFFFFFF00000000ull, 0xFFFFFFFFull};
#define NS32 (sizeof srcs32 / sizeof srcs32[0])
#define NS64 (sizeof srcs64 / sizeof srcs64[0])

// ---- BEXTR immediate: start x len grid. The control must be a compile-time
// constant, so the grid is unrolled by the preprocessor. The grid contains
// every width boundary (start/len 0,1,31,32,33,63,64,65,127,128,255), and the
// upper 16 bits of the control carry garbage that must be ignored.
#define LENS(S, M) M(S, 0) M(S, 1) M(S, 2) M(S, 4) M(S, 7) M(S, 8) M(S, 15) M(S, 16) M(S, 31) M(S, 32) M(S, 33) M(S, 48) M(S, 63) M(S, 64) M(S, 65) M(S, 100) M(S, 128) M(S, 255)
#define STARTS(X) X(0) X(1) X(2) X(4) X(7) X(8) X(15) X(16) X(31) X(32) X(33) X(48) X(63) X(64) X(65) X(100) X(128) X(255)
#define CTL(S, L) (((L) << 8) | (S))
// three sources per grid point, with and without garbage in control bits 31:16
#define PT32(X, S, L, C)                                                                \
  RES[NR] = BEXTRI32(X, C); REF[NR++] = ref_bextr(X, C, 32);
#define B32(S, L)                                                                       \
  PT32(0xFFFFFFFFu, S, L, CTL(S, L)) PT32(0xA5C3E1F7u, S, L, CTL(S, L))                 \
  PT32(0x80000001u, S, L, CTL(S, L) | 0xBEEF0000u) PT32(0x12345678u, S, L, CTL(S, L) | 0xBEEF0000u)
#define PT64(X, S, L, C)                                                                \
  RES[NR] = BEXTRI64(X, C); REF[NR++] = ref_bextr(X, C, 64);
#define B64(S, L)                                                                       \
  PT64(~0ull, S, L, CTL(S, L)) PT64(0xA5C3E1F7D2B49608ull, S, L, CTL(S, L))             \
  PT64(0x8000000000000001ull, S, L, CTL(S, L) | 0xBEEF0000u)                            \
  PT64(0x0123456789ABCDEFull, S, L, CTL(S, L) | 0xBEEF0000u)

#ifdef TBM_ORACLE
// reference build: the "intrinsic" is the reference itself
#define BEXTRI32(x, c) ((uint32_t)ref_bextr((uint32_t)(x), (c), 32))
#define BEXTRI64(x, c) ref_bextr(x, (c), 64)
#define HW_CHECK 1
#else
// The source goes through a volatile copy: clang 23 constant-folds __bextri_u32/u64
// with two constant operands in the front end, so with literal sources the
// intrinsic would never reach the pass (and nothing of the lowering would be tested).
static inline unsigned opq32(unsigned x) { volatile unsigned v = x; return v; }
static inline unsigned long long opq64(unsigned long long x) { volatile unsigned long long v = x; return v; }
#define BEXTRI32(x, c) __bextri_u32(opq32((unsigned)(x)), (c))
#define BEXTRI64(x, c) __bextri_u64(opq64(x), (c))
#define HW_CHECK 0
#endif

static uint64_t RES[4 * 18 * 18 + 8], REF[4 * 18 * 18 + 8];
static unsigned NR;
// one function per start value keeps the compile time linear
#define DEFROW32(S) static NOINLINE void r32_##S(void) { LENS(S, B32) }
#define CALL32(S) r32_##S();
STARTS(DEFROW32)
#if BW == 64
#define DEFROW64(S) static NOINLINE void r64_##S(void) { LENS(S, B64) }
#define CALL64(S) r64_##S();
STARTS(DEFROW64)
#endif

static NOINLINE void finish(uint64_t *h, uint64_t *refh) {
  *h = BASE; *refh = BASE;
  for (unsigned i = 0; i < NR; i++) { *h = fnv_u64(*h, RES[i]); *refh = fnv_u64(*refh, REF[i]); }
  NR = 0;
}
static NOINLINE void t_bextri32(void) {
  uint64_t h, refh;
  STARTS(CALL32)
  finish(&h, &refh);
  out("bextri32_grid", h);
  // The intrinsic result must equal the reference (in the oracle build both are
  // the reference; the real BMI1 instruction is compared in t_ref_vs_hw).
  out("bextri32_equals_ref", h == refh);
}
#if BW == 64
static NOINLINE void t_bextri64(void) {
  uint64_t h, refh;
  STARTS(CALL64)
  finish(&h, &refh);
  out("bextri64_grid", h);
  out("bextri64_equals_ref", h == refh);
}
#endif

// Published constants, hand-computed from the definition (start 4, len 8 of 0xDEADBEEF
// is 0xEE; start 0 len 32 is the value itself; start 32 gives 0, len 0 gives 0).
static NOINLINE void t_known(void) {
  int ok = 1;
  ok &= BEXTRI32(0xDEADBEEFu, 0x0804) == 0xEE;
  ok &= BEXTRI32(0xDEADBEEFu, 0x2000) == 0xDEADBEEFu;
  ok &= BEXTRI32(0xDEADBEEFu, 0x0020) == 0;
  ok &= BEXTRI32(0xDEADBEEFu, 0x0004) == 0;
  ok &= BEXTRI32(0xDEADBEEFu, 0xFF00) == 0xDEADBEEFu;
  ok &= BEXTRI32(0xDEADBEEFu, 0x1004) == 0xDBEEu;
  ok &= BEXTRI32(0xFFFFFFFFu, 0x1F01) == 0x7FFFFFFFu;
  ok &= BEXTRI32(0xFFFFFFFFu, 0x2001) == 0x7FFFFFFFu;
#if BW == 64
  ok &= BEXTRI64(0xDEADBEEFCAFEF00Dull, 0x1008) == 0xFEF0u;
  ok &= BEXTRI64(0xDEADBEEFCAFEF00Dull, 0x2000) == 0xCAFEF00Dull &&
        BEXTRI64(0xDEADBEEFCAFEF00Dull, 0x4000) == 0xDEADBEEFCAFEF00Dull;
  ok &= BEXTRI64(0xDEADBEEFCAFEF00Dull, 0x2020) == 0xDEADBEEFull;
  ok &= BEXTRI64(0xDEADBEEFCAFEF00Dull, 0x0040) == 0;
  ok &= BEXTRI64(0xFFFFFFFFFFFFFFFFull, 0x3F01) == 0x7FFFFFFFFFFFFFFFull;
  ok &= BEXTRI64(0xFFFFFFFFFFFFFFFFull, 0x4001) == 0x7FFFFFFFFFFFFFFFull;
#endif
  out("known_vectors", ok);
}

#ifdef TBM_ORACLE
// The real BMI1 BEXTR instruction (SDE -hsw) against the reference: same field
// rule, same control layout. 65536 controls x 10 sources, both widths.
static NOINLINE void t_ref_vs_hw(void) {
  unsigned bad = 0;
  for (unsigned c = 0; c < 65536; c++)
    for (unsigned k = 0; k < NS32; k++) {
      bad += _bextr2_u32((unsigned)srcs32[k], c) != (unsigned)ref_bextr(srcs32[k], c, 32);
#if BW == 64
      bad += _bextr2_u64(srcs64[k], c) != ref_bextr(srcs64[k], c, 64);
#endif
    }
  out("ref_matches_bmi1_bextr", bad == 0);
}
#else
// rung: the lowered intrinsic must agree with the reference over the whole grid
static NOINLINE void t_ref_vs_hw(void) {
  uint64_t h, refh, h2, refh2;
  STARTS(CALL32)
  finish(&h, &refh);
  h2 = h; refh2 = refh; h = refh = 0;
#if BW == 64
  STARTS(CALL64)
  finish(&h, &refh);
#endif
  h = h == refh && h2 == refh2;
  refh = 1;
  out("ref_matches_bmi1_bextr", h == refh);
}
#endif

// ---- the TBM instructions that are plain bit arithmetic (generic IR) ----------------
#ifdef TBM_ORACLE
#define F32(name, ref) ((uint32_t)ref_##ref((uint32_t)(x), M32))
#define F64(name, ref) ref_##ref(x, ~0ull)
#else
#define F32(name, ref) __##name##_u32((unsigned)(x))
#define F64(name, ref) __##name##_u64(x)
#endif
static NOINLINE void t_bitops(void) {
  uint64_t h[9];
  for (int i = 0; i < 9; i++) h[i] = BASE;
  for (int i = 0; i < ITERS; i++) {
    uint64_t x = i < 1000 ? (i & 1 ? ~(uint64_t)(i / 2) : (uint64_t)(i / 2)) : rnd();
    if (!(i & 3)) x &= 0xFFFFFFFFull;
    if (!(i & 7)) x = (x << (rnd() & 63)) | (rnd() & 1 ? 0 : 0xFF);
    h[0] = fnv_u64(h[0], F32(blcfill, blcfill));
#if BW == 64
    h[0] = fnv_u64(h[0], F64(blcfill, blcfill));
#endif
    h[1] = fnv_u64(h[1], F32(blci, blci));
#if BW == 64
    h[1] = fnv_u64(h[1], F64(blci, blci));
#endif
    h[2] = fnv_u64(h[2], F32(blcic, blcic));
#if BW == 64
    h[2] = fnv_u64(h[2], F64(blcic, blcic));
#endif
    h[3] = fnv_u64(h[3], F32(blcmsk, blcmsk));
#if BW == 64
    h[3] = fnv_u64(h[3], F64(blcmsk, blcmsk));
#endif
    h[4] = fnv_u64(h[4], F32(blcs, blcs));
#if BW == 64
    h[4] = fnv_u64(h[4], F64(blcs, blcs));
#endif
    h[5] = fnv_u64(h[5], F32(blsfill, blsfill));
#if BW == 64
    h[5] = fnv_u64(h[5], F64(blsfill, blsfill));
#endif
    h[6] = fnv_u64(h[6], F32(blsic, blsic));
#if BW == 64
    h[6] = fnv_u64(h[6], F64(blsic, blsic));
#endif
    h[7] = fnv_u64(h[7], F32(t1mskc, t1mskc));
#if BW == 64
    h[7] = fnv_u64(h[7], F64(t1mskc, t1mskc));
#endif
    h[8] = fnv_u64(h[8], F32(tzmsk, tzmsk));
#if BW == 64
    h[8] = fnv_u64(h[8], F64(tzmsk, tzmsk));
#endif
  }
  static const char *names[] = {"blcfill", "blci", "blcic", "blcmsk", "blcs", "blsfill", "blsic", "t1mskc", "tzmsk"};
  for (int i = 0; i < 9; i++) out(names[i], h[i]);
}

int main(void) {
  t_known();
  t_bextri32();
#if BW == 64
  t_bextri64();
#endif
  t_ref_vs_hw();
  t_bitops();
  return 0;
}
