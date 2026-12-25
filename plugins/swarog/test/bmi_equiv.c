// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 3: BMI1 / BMI2 / LZCNT / POPCNT / MOVBE / ADX / MULX equivalence.
// Build with -mbmi -mbmi2 -mlzcnt -mpopcnt -mmovbe -madx -DBW=32 or -DBW=64
// (the 64-bit intrinsics do not exist in -m32 mode, so the widths are two
// groups). The native instructions (SDE -hsw) are the oracle; every lowered
// rung must print the same hash on every line.
#include "equiv_common.h"
#include <x86intrin.h>

#ifndef ITERS
#define ITERS 100000
#endif
#ifndef BW
#define BW 32
#endif

#if BW == 64
typedef unsigned long long T;
#define BEXTR(a, s, l) _bextr_u64(a, s, l)
#define BEXTR2(a, c) _bextr2_u64(a, c)
#define BZHI(a, i) _bzhi_u64(a, i)
#define PDEP(a, m) _pdep_u64(a, m)
#define PEXT(a, m) _pext_u64(a, m)
#define ANDN(a, b) _andn_u64(a, b)
#define BLSI(a) _blsi_u64(a)
#define BLSR(a) _blsr_u64(a)
#define BLSMSK(a) _blsmsk_u64(a)
#define TZCNT(a) _tzcnt_u64(a)
#define LZCNT(a) _lzcnt_u64(a)
#define POPCNT(a) ((uint64_t)_mm_popcnt_u64(a))
#define BSWAP(a) ((uint64_t)_bswap64((long long)(a)))
#define ROL(a, c) __rolq(a, c)
#define ROR(a, c) __rorq(a, c)
#define MULX(a, b, hi) _mulx_u64(a, b, hi)
#define ADDC(c, a, b, o) _addcarry_u64(c, a, b, o)
#define ADDCX(c, a, b, o) _addcarryx_u64(c, a, b, o)
#define SUBB(c, a, b, o) _subborrow_u64(c, a, b, o)
#define LOADBE(p) ((uint64_t)_loadbe_i64(p))
#define STOREBE(p, v) _storebe_i64(p, (long long)(v))
#else
typedef uint32_t T;
#define BEXTR(a, s, l) _bextr_u32(a, s, l)
#define BEXTR2(a, c) _bextr2_u32(a, c)
#define BZHI(a, i) _bzhi_u32(a, i)
#define PDEP(a, m) _pdep_u32(a, m)
#define PEXT(a, m) _pext_u32(a, m)
#define ANDN(a, b) _andn_u32(a, b)
#define BLSI(a) _blsi_u32(a)
#define BLSR(a) _blsr_u32(a)
#define BLSMSK(a) _blsmsk_u32(a)
#define TZCNT(a) _tzcnt_u32(a)
#define LZCNT(a) _lzcnt_u32(a)
#define POPCNT(a) ((uint32_t)_mm_popcnt_u32(a))
#define BSWAP(a) ((uint32_t)_bswap((int)(a)))
#define ROL(a, c) __rold(a, c)
#define ROR(a, c) __rord(a, c)
#define MULX(a, b, hi) _mulx_u32(a, b, hi)
#define ADDC(c, a, b, o) _addcarry_u32(c, a, b, o)
#define ADDCX(c, a, b, o) _addcarryx_u32(c, a, b, o)
#define SUBB(c, a, b, o) _subborrow_u32(c, a, b, o)
#define LOADBE(p) ((uint32_t)_loadbe_i32(p))
#define STOREBE(p, v) _storebe_i32(p, (int)(v))
#endif

#define NOINLINE __attribute__((noinline))
#define ALLONES ((T) ~(T)0)
#define TOP ((T)1 << (BW - 1))

// Interesting values: used as sources and as masks.
static T edge[] = {0, ALLONES, 1, TOP, TOP - 1, (T)0x5555555555555555ull, (T)0xAAAAAAAAAAAAAAAAull,
                   (T)0x0F0F0F0F0F0F0F0Full, (T)0xF0F0F0F0F0F0F0F0ull, (T)0x00FF00FF00FF00FFull,
                   (T)0xFF00FF00FF00FF00ull, (T)0x0123456789ABCDEFull, (T)0xDEADBEEFCAFEF00Dull,
                   (T)0x8000000100000001ull, (T)0xFFFF0000FFFF0000ull, (T)0x3333333333333333ull,
                   (T)0x0000FFFF0000FFFFull, (T)0x80000000u, (T)0x7FFFFFFFu, (T)0xFFFFFFFFu};
#define NEDGE (sizeof edge / sizeof edge[0])

static T gen(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: return edge[(r >> 8) % NEDGE];
  case 1: return (T)rnd() & (T)rnd(); // sparse
  case 2: return (T)rnd() | (T)rnd(); // dense
  case 3: return (T)1 << ((r >> 8) % BW);
  default: return (T)rnd();
  }
}

static uint64_t H(uint64_t h, T v) { return fnv_u64(h, (uint64_t)v); }
// printed under a stable name
static void out(const char *name, uint64_t h) { printf("%s %016llx\n", name, (unsigned long long)h); }
#define BASE 0xCBF29CE484222325ull

// ---- BEXTR: every (start, len) pair and the 16 upper control bits ---------------
static NOINLINE void t_bextr_sweep(void) {
  uint64_t h = BASE;
  T srcs[] = {ALLONES, 0, TOP | 1, (T)0x0123456789ABCDEFull, (T)0xA5A5A5A5A5A5A5A5ull, 0, 0, 0};
  for (int i = 5; i < 8; i++)
    srcs[i] = (T)rnd();
  for (unsigned c = 0; c < 65536; c++)
    for (int i = 0; i < 8; i++) {
      T ctl = (T)c | ((T)rnd() << 16); // bits 16.. are ignored by the hardware
      if (c & 1) ctl = c;
      h = H(h, BEXTR2(srcs[i], ctl));
    }
  out("bextr_sweep", h);
}
static NOINLINE void t_bextr_startlen(void) {
  uint64_t h = BASE;
  for (unsigned s = 0; s < 300; s++)
    for (unsigned l = 0; l < 300; l += (l < 70 || l > 250 ? 1 : 7))
      for (int i = 0; i < 4; i++)
        h = H(h, BEXTR(edge[i * 3 + 1], s, l));
  out("bextr_startlen", h);
}
static NOINLINE void t_bextr_random(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen(), c = (T)rnd();
    if (i & 1) c = (c & ~(T)0xFFFF) | ((T)rnd() & 0x3F3F); // start/len mostly in range
    h = H(h, BEXTR2(a, c));
  }
  out("bextr_random", h);
}

// ---- BZHI: every index 0..255 ---------------------------------------------------
static NOINLINE void t_bzhi_sweep(void) {
  uint64_t h = BASE;
  for (unsigned i = 0; i < 256; i++)
    for (unsigned k = 0; k < NEDGE; k++) {
      h = H(h, BZHI(edge[k], i));
      h = H(h, BZHI(edge[k], i | ((unsigned)rnd() & ~255u))); // bits 8.. are ignored
    }
  out("bzhi_sweep", h);
}
static NOINLINE void t_bzhi_random(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen();
    unsigned idx = (i & 1) ? (unsigned)rnd() : (unsigned)(rnd() % (BW + 4));
    h = H(h, BZHI(a, idx));
  }
  out("bzhi_random", h);
}

// ---- PDEP / PEXT ----------------------------------------------------------------
static T mask_edge(unsigned i) {
  if (i < BW) return (T)1 << i;                         // single bits
  if (i < 2 * BW) return ~((T)1 << (i - BW));           // all but one
  return edge[i - 2 * BW];
}
#define NMASK (2 * BW + NEDGE)
static NOINLINE void t_pdep_masks(void) {
  uint64_t h = BASE;
  T srcs[] = {0, ALLONES, (T)rnd(), (T)rnd(), (T)0x5555555555555555ull, TOP | 1};
  for (unsigned m = 0; m < NMASK; m++)
    for (int s = 0; s < 6; s++)
      h = H(h, PDEP(srcs[s], mask_edge(m)));
  out("pdep_masks", h);
}
static NOINLINE void t_pext_masks(void) {
  uint64_t h = BASE;
  T srcs[] = {0, ALLONES, (T)rnd(), (T)rnd(), (T)0x5555555555555555ull, TOP | 1};
  for (unsigned m = 0; m < NMASK; m++)
    for (int s = 0; s < 6; s++)
      h = H(h, PEXT(srcs[s], mask_edge(m)));
  out("pext_masks", h);
}
static NOINLINE void t_pdep_random(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) h = H(h, PDEP(gen(), gen()));
  out("pdep_random", h);
}
static NOINLINE void t_pext_random(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) h = H(h, PEXT(gen(), gen()));
  out("pext_random", h);
}
static NOINLINE void t_pdep_pext_roundtrip(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS / 2; i++) {
    T x = gen(), m = gen();
    T d = PDEP(x, m), e = PEXT(d, m);
    h = H(H(H(h, d), e), PEXT(x, m));
  }
  out("pdep_pext_roundtrip", h);
}

// Constant masks: the lowering emits straight-line shifts/ands (one per run of
// mask bits). The sources are random, the masks are literals at every call.
#define CMASKS(X)                                                                          \
  X(0x0000000000000000ull) X(0xFFFFFFFFFFFFFFFFull) X(0x0000000000000001ull)              \
  X(0x8000000000000000ull) X(0x0000000080000000ull) X(0x5555555555555555ull)              \
  X(0xAAAAAAAAAAAAAAAAull) X(0x00FF00FF00FF00FFull) X(0xFF00FF00FF00FF00ull)              \
  X(0x0F0F0F0F0F0F0F0Full) X(0xF0F0F0F0F0F0F0F0ull) X(0x0000FFFF0000FFFFull)              \
  X(0x7FFFFFFFFFFFFFFFull) X(0xFFFFFFFFFFFFFFFEull) X(0x00000000FFFFFFFFull)              \
  X(0xFFFFFFFF00000000ull) X(0x123456789ABCDEF0ull) X(0x00000001FFFFFFFEull)              \
  X(0x8000000000000001ull) X(0x0000FFFFFFFF0000ull) X(0x3333333333333333ull)              \
  X(0x0000000000FF0000ull) X(0x000000000000FFFFull) X(0xFEDCBA9876543210ull)              \
  X(0x00000000000000FFull) X(0x1111111111111111ull) X(0x80000000FFFFFFFFull)
#define CPDEP(M) h = H(h, PDEP(a, (T)(M))); h = H(h, PDEP(b, (T)(M)));
#define CPEXT(M) h = H(h, PEXT(a, (T)(M))); h = H(h, PEXT(b, (T)(M)));
static NOINLINE void t_pdep_const(void) {
  uint64_t h = BASE;
  for (int i = 0; i < 2000; i++) {
    T a = gen(), b = (T)rnd();
    CMASKS(CPDEP)
  }
  out("pdep_const", h);
}
static NOINLINE void t_pext_const(void) {
  uint64_t h = BASE;
  for (int i = 0; i < 2000; i++) {
    T a = gen(), b = (T)rnd();
    CMASKS(CPEXT)
  }
  out("pext_const", h);
}

// ---- BMI1 generic-IR forms, LZCNT, POPCNT, BSWAP, rotates ------------------------
static NOINLINE void t_bmi1_misc(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen(), b = gen();
    h = H(h, ANDN(a, b));
    h = H(h, BLSI(a));
    h = H(h, BLSR(a));
    h = H(h, BLSMSK(a));
  }
  out("andn_blsi_blsr_blsmsk", h);
}
static NOINLINE void t_tzlz(void) { // includes the zero input of tzcnt/lzcnt
  uint64_t h = BASE;
  h = H(H(h, TZCNT(0)), LZCNT(0));
  for (unsigned i = 0; i < BW; i++) {
    h = H(h, TZCNT((T)1 << i));
    h = H(h, LZCNT((T)1 << i));
    h = H(h, TZCNT(ALLONES << i));
    h = H(h, LZCNT(ALLONES >> i));
  }
  for (int i = 0; i < ITERS; i++) {
    T a = gen();
    h = H(h, TZCNT(a));
    h = H(h, LZCNT(a));
    h = H(h, POPCNT(a));
    if ((uint32_t)a) {
      h = H(h, (T)__bsfd((int)a)); // 32-bit forms; bsf/bsr leave 0 undefined
      h = H(h, (T)__bsrd((int)a));
    }
  }
  out("tzcnt_lzcnt_popcnt", h);
  uint64_t g = BASE;
  g = H(H(H(g, __tzcnt_u16(0)), __lzcnt16(0)), (T)__tzcnt_u16(0x8000));
  for (int i = 0; i < ITERS; i++) {
    unsigned short v = (unsigned short)gen();
    g = H(H(g, __tzcnt_u16(v)), __lzcnt16(v));
  }
  out("tzcnt16_lzcnt16", g);
}
static NOINLINE void t_bswap_rot(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen();
    int c = (int)rnd();
    h = H(h, BSWAP(a));
    h = H(h, ROL(a, c));
    h = H(h, ROR(a, c));
  }
  out("bswap_rol_ror", h);
}
static NOINLINE void t_movbe(void) {
  uint64_t h = BASE;
  unsigned char buf[32];
  for (int i = 0; i < ITERS / 4; i++) {
    for (int k = 0; k < 32; k++) buf[k] = (unsigned char)rnd();
    int off = (int)(rnd() & 7); // unaligned
    h = H(h, LOADBE(buf + off));
    h = H(h, (T)(unsigned short)_loadbe_i16(buf + off));
    h = H(h, (T)(uint32_t)_loadbe_i32(buf + off));
    T v = gen();
    memset(buf, 0xA5, sizeof buf);
    STOREBE(buf + off, v);
    _storebe_i16(buf + 16, (short)v);
    _storebe_i32(buf + 20, (int)v);
    for (int k = 0; k < 32; k++) h = fnv_byte(h, buf[k]);
  }
  out("movbe_loadbe_storebe", h);
}
static NOINLINE void t_mulx(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen(), b = gen(), hi;
    T lo = MULX(a, b, &hi);
    h = H(H(h, lo), hi);
  }
  out("mulx", h);
}
static NOINLINE void t_adx(void) {
  uint64_t h = BASE;
  for (int i = 0; i < ITERS; i++) {
    T a = gen(), b = gen(), o1, o2, o3, o4;
    unsigned char c = (unsigned char)(rnd() & 1);
    unsigned char c1 = ADDC(c, a, b, &o1);
    unsigned char c2 = ADDCX(c, a, b, &o2);
    unsigned char c3 = SUBB(c, a, b, &o3);
    unsigned char c4 = SUBB(c1, o1, b, &o4); // chained
    h = H(H(H(H(h, o1), o2), o3), o4);
    h = fnv_byte(fnv_byte(fnv_byte(fnv_byte(h, c1), c2), c3), c4);
  }
  // a 256-bit add and subtract made of chained carries
  for (int i = 0; i < ITERS / 8; i++) {
    T x[4], y[4], s[4], d[4];
    for (int k = 0; k < 4; k++) { x[k] = gen(); y[k] = gen(); }
    unsigned char c = 0, bw = 0;
    for (int k = 0; k < 4; k++) { c = ADDC(c, x[k], y[k], &s[k]); bw = SUBB(bw, x[k], y[k], &d[k]); }
    for (int k = 0; k < 4; k++) h = H(H(h, s[k]), d[k]);
    h = fnv_byte(fnv_byte(h, c), bw);
  }
  out("adc_sbb_chains", h);
}

int main(void) {
  t_bextr_sweep();
  t_bextr_startlen();
  t_bextr_random();
  t_bzhi_sweep();
  t_bzhi_random();
  t_pdep_masks();
  t_pext_masks();
  t_pdep_random();
  t_pext_random();
  t_pdep_pext_roundtrip();
  t_pdep_const();
  t_pext_const();
  t_bmi1_misc();
  t_tzlz();
  t_bswap_rot();
  t_movbe();
  t_mulx();
  t_adx();
  return 0;
}
