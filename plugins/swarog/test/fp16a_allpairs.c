// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: the proof for the operations with two operands. All 2^32 pairs of inputs
// against an exact reference in integers, which shares no code with the lowering.
//
//   fp16a_allpairs <op> <mode> <first block> <blocks> [step]
//     op: add sub mul div min max (sqrt has one operand: block b is then ignored beyond 0)
//     mode: 0 nearest, 1 down, 2 up, 3 toward zero: MXCSR.RC (min and max do not round);
//           8..11: the same four as embedded rounding, under MXCSR.RC = up (add sub mul div)
//   one block = one first operand with all 65536 second operands. One line per block:
//     <op> <mode> <block> <checksum of the 65536 results> <results that differ from the reference>
// Two runs, also on two machines, are compared line by line. Exit status 1: a result differed.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { ADD, SUB, MUL, DIV, MIN, MAX, NOPS };
static const char *const names[NOPS] = {"add", "sub", "mul", "div", "min", "max"};

// ---- the reference ------------------------------------------------------------
static int isnan16(unsigned x) { return (x & 0x7FFF) > 0x7C00; }
static int isinf16(unsigned x) { return (x & 0x7FFF) == 0x7C00; }
// finite x = (-1)^sign * m * 2^e
static void decode(unsigned x, unsigned *m, int *e) {
  unsigned ex = (x >> 10) & 31, fr = x & 1023;
  *m = ex ? fr | 1024 : fr;
  *e = (ex ? (int)ex : 1) - 25;
}
// (-1)^sign * (mag + something in (0,1) if sticky) * 2^exp, mag != 0, rounded once
static unsigned round16(unsigned sign, uint64_t mag, int exp, int sticky, int mode) {
  int top = 63 - __builtin_clzll(mag) + exp;
  int lsb = top - 10 < -24 ? -24 : top - 10;
  int sh = lsb - exp;
  uint64_t q;
  int guard = 0, rest = sticky;
  if (sh <= 0) q = mag << -sh;
  else if (sh > 63) q = 0, rest = 1;
  else {
    q = mag >> sh;
    guard = (mag >> (sh - 1)) & 1;
    rest |= (mag & ((1ull << (sh - 1)) - 1)) != 0;
  }
  int inc = mode == 0 ? guard && (rest || (q & 1)) : mode == 1 ? sign && (guard || rest)
            : mode == 2 ? !sign && (guard || rest) : 0;
  uint64_t h = ((uint64_t)(lsb + 24) << 10) + q + inc;
  if (h >= 0x7C00)
    h = (mode == 0 || (mode == 1 && sign) || (mode == 2 && !sign)) ? 0x7C00 : 0x7BFF;
  return (unsigned)h | (sign << 15);
}
static unsigned reference(int op, unsigned a, unsigned b, int mode) {
  unsigned sa = a >> 15, sb = b >> 15, ma, mb;
  int ea, eb;
  if (op == MIN || op == MAX) { // NaN or two zeros: the second operand, unchanged
    if (isnan16(a) || isnan16(b) || !((a | b) & 0x7FFF)) return b;
    int ka = sa ? -(int)(a & 0x7FFF) : (int)a, kb = sb ? -(int)(b & 0x7FFF) : (int)b;
    return (op == MIN ? ka < kb : ka > kb) ? a : b;
  }
  if (isnan16(a)) return a | 0x200;
  if (isnan16(b)) return b | 0x200;
  decode(a, &ma, &ea);
  decode(b, &mb, &eb);
  if (op == ADD || op == SUB) {
    if (op == SUB) sb ^= 1;
    if (isinf16(a)) return isinf16(b) && sa != sb ? 0xFE00 : a;
    if (isinf16(b)) return (sb << 15) | 0x7C00;
    // in units of 2^-24 both are integers below 2^41
    int64_t x = (int64_t)ma << (ea + 24), y = (int64_t)mb << (eb + 24);
    int64_t s = (sa ? -x : x) + (sb ? -y : y);
    if (s == 0) return (sa == sb ? sa : mode == 1) << 15;
    return round16(s < 0, s < 0 ? (uint64_t)-s : (uint64_t)s, -24, 0, mode);
  }
  unsigned sr = sa ^ sb;
  if (op == MUL) {
    if (isinf16(a) || isinf16(b))
      return (!(a & 0x7FFF) || !(b & 0x7FFF)) ? 0xFE00 : (sr << 15) | 0x7C00;
    if (!ma || !mb) return sr << 15;
    return round16(sr, (uint64_t)ma * mb, ea + eb, 0, mode);
  }
  if (isinf16(a)) return isinf16(b) ? 0xFE00 : (sr << 15) | 0x7C00;
  if (isinf16(b)) return sr << 15;
  if (!mb) return ma ? (sr << 15) | 0x7C00 : 0xFE00;
  if (!ma) return sr << 15;
  uint64_t num = (uint64_t)ma << 40;
  return round16(sr, num / mb, ea - eb - 40, num % mb != 0, mode);
}

// ---- the operation under test ----------------------------------------------------
#define STATIC(name, op)                                                                           \
  __attribute__((noinline)) static __m512h name(int rc, __m512h x, __m512h y) {                    \
    switch (rc) {                                                                                  \
    case 0: return _mm512_##op##_round_ph(x, y, 8);                                                \
    case 1: return _mm512_##op##_round_ph(x, y, 9);                                                \
    case 2: return _mm512_##op##_round_ph(x, y, 10);                                               \
    default: return _mm512_##op##_round_ph(x, y, 11);                                              \
    }                                                                                              \
  }
STATIC(add_rc, add) STATIC(sub_rc, sub) STATIC(mul_rc, mul) STATIC(div_rc, div)

__attribute__((noinline)) static void run32(int op, int mode, const uint16_t *a, const uint16_t *b, uint16_t *r) {
  __m512h x = _mm512_loadu_ph(a), y = _mm512_loadu_ph(b), z;
  if (mode >= 8) {
    int rc = mode - 8;
    z = op == ADD ? add_rc(rc, x, y) : op == SUB ? sub_rc(rc, x, y) : op == MUL ? mul_rc(rc, x, y) : div_rc(rc, x, y);
  } else
    switch (op) {
    case ADD: z = _mm512_add_ph(x, y); break;
    case SUB: z = _mm512_sub_ph(x, y); break;
    case MUL: z = _mm512_mul_ph(x, y); break;
    case DIV: z = _mm512_div_ph(x, y); break;
    case MIN: z = _mm512_min_ph(x, y); break;
    default: z = _mm512_max_ph(x, y); break;
    }
  _mm512_storeu_ph(r, z);
}

int main(int argc, char **argv) {
  if (argc < 5) { fprintf(stderr, "usage: %s op mode first blocks [step]\n", argv[0]); return 2; }
  int op = 0;
  while (op < NOPS && strcmp(argv[1], names[op])) op++;
  int mode = atoi(argv[2]);
  unsigned first = strtoul(argv[3], 0, 0), count = strtoul(argv[4], 0, 0);
  unsigned step = argc > 5 ? strtoul(argv[5], 0, 0) : 1;
  if (op == NOPS || mode < 0 || (mode > 3 && mode < 8) || mode > 11 || (mode >= 8 && op > DIV) || !step) return 2;
  uint64_t bad_total = 0;
  for (unsigned n = 0; n < count && first + n * step < 0x10000; n++) {
    unsigned block = first + n * step;
    uint16_t a[32], b[32], r[32];
    uint64_t h = 0xCBF29CE484222325ull, bad = 0;
    for (int i = 0; i < 32; i++) a[i] = block;
    for (unsigned y = 0; y < 0x10000; y += 32) {
      for (int i = 0; i < 32; i++) b[i] = y + i;
      _mm_setcsr(0x1F80 | (unsigned)(mode >= 8 ? 2 : mode) << 13);
      run32(op, mode, a, b, r);
      _mm_setcsr(0x1F80);
      for (int i = 0; i < 32; i++) {
        h = (h ^ r[i]) * 0x100000001B3ull;
        unsigned want = reference(op, block, y + i, mode & 3);
        if (r[i] != want && bad++ < 4)
          fprintf(stderr, "%s mode %d: %04x %04x gives %04x, expected %04x\n", names[op], mode, block, y + i, r[i], want);
      }
    }
    printf("%s %d %04x %016llx %llu\n", names[op], mode, block, (unsigned long long)h, (unsigned long long)bad);
    bad_total += bad;
  }
  return bad_total ? 1 : 0;
}
