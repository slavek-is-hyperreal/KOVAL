// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Independent reference test for binary16 (_Float16) and bfloat16 (__bf16) operations lowered
// for a 32-bit target without SSE2 (pentium3, -m32). The reference uses plain integer arithmetic
// (and exact 128-bit integers in units of 2^-48 for FMA) and shares no code with the helpers.
//
// Compile with -O2 -fno-math-errno (-mf16c or -msse2 -frounding-math) lowered to pentium3 -m32.
// Usage:
//   half_nosse2_ref quick           all 65536 halves for 1-op ops, dense/edge conversions,
//                                   512x512 pairs for + - * / frem minmax copysign, fma edges,
//                                   atomicrmw, vectors, bfloat
//   half_nosse2_ref all             quick + 4096x4096 pairs for + - * / (default if no args)
//   half_nosse2_ref pairs4096        4096x4096 pairs for + - * / only
//   half_nosse2_ref f32 PART COUNT  all 2^32 float bit patterns to half, split into COUNT parts

#ifdef SWAROG_NOLIBC
int printf(const char *, ...);
int strcmp(const char *, const char *);
unsigned long strtoul(const char *, char **, int);
void *memcpy(void *, const void *, __SIZE_TYPE__);
#else
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#endif

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;
typedef signed char i8;
typedef short i16;
typedef int i32;
typedef long long i64;
typedef _Float16 v4f16 __attribute__((vector_size(8)));
typedef _Float16 v8f16 __attribute__((vector_size(16)));
typedef _Float16 v16f16 __attribute__((vector_size(32)));

#define NI __attribute__((noinline))

static u16 hbits(_Float16 h) { u16 r; memcpy(&r, &h, 2); return r; }
static _Float16 hval(u16 b) { _Float16 r; memcpy(&r, &b, 2); return r; }
static u32 fbits(float f) { u32 r; memcpy(&r, &f, 4); return r; }
static float fval(u32 b) { float r; memcpy(&r, &b, 4); return r; }
static double dval(u64 b) { double r; memcpy(&r, &b, 8); return r; }
static long double ldval(u64 m, u16 se) {
  unsigned char buf[16] = {0};
  long double r;
  memcpy(buf, &m, 8);
  memcpy(buf + 8, &se, 2);
  memcpy(&r, buf, sizeof(r));
  return r;
}

// ---- exact 128-bit unsigned integer (no __uint128_t on i386) -------------------
typedef struct { u64 lo, hi; } u128;
static u128 u128_from(u64 lo) { u128 r = {lo, 0}; return r; }
static int u128_zero(u128 a) { return a.lo == 0 && a.hi == 0; }
static int u128_ge(u128 a, u128 b) { return a.hi > b.hi || (a.hi == b.hi && a.lo >= b.lo); }
static u128 u128_add(u128 a, u128 b) {
  u128 r;
  r.lo = a.lo + b.lo;
  r.hi = a.hi + b.hi + (r.lo < a.lo);
  return r;
}
static u128 u128_sub(u128 a, u128 b) {
  u128 r;
  r.lo = a.lo - b.lo;
  r.hi = a.hi - b.hi - (a.lo < b.lo);
  return r;
}
static u128 u128_shl(u128 a, int sh) {
  u128 r = {0, 0};
  if (sh <= 0) return a;
  if (sh >= 128) return r;
  if (sh >= 64) { r.hi = a.lo << (sh - 64); return r; }
  r.hi = (a.hi << sh) | (a.lo >> (64 - sh));
  r.lo = a.lo << sh;
  return r;
}
static int u128_bitlen(u128 a) {
  if (a.hi) return 64 + (64 - __builtin_clzll(a.hi));
  if (a.lo) return 64 - __builtin_clzll(a.lo);
  return 0;
}
static int u128_bit(u128 a, int pos) {
  if (pos < 0 || pos >= 128) return 0;
  return (int)((pos >= 64 ? (a.hi >> (pos - 64)) : (a.lo >> pos)) & 1);
}
static int u128_low_nonzero(u128 a, int count) {
  if (count <= 0) return 0;
  if (count >= 128) return !u128_zero(a);
  if (count > 64) return a.lo != 0 || (a.hi & ((1ull << (count - 64)) - 1)) != 0;
  if (count == 64) return a.lo != 0;
  return (a.lo & ((1ull << count) - 1)) != 0;
}

// ---- independent IEEE 754 binary16 reference -----------------------------------
static int ref_isnan16(u16 x) { return (x & 0x7FFF) > 0x7C00; }
static int ref_isinf16(u16 x) { return (x & 0x7FFF) == 0x7C00; }
static int ref_iszero16(u16 x) { return (x & 0x7FFF) == 0; }

// Round positive nonzero (mag + eps) * 2^exp using exact guard/round/sticky bits.
static u16 ref_round16_u128(u16 sign, u128 mag, int exp, int sticky) {
  int bl = u128_bitlen(mag);
  if (bl == 0) return sign;
  int top = exp + bl - 1;
  if (top > 15) return sign | 0x7C00;
  int lsb = top - 10;
  if (lsb < -24) lsb = -24;
  int sh = lsb - exp;
  if (sh < 0) {
    u128 v = u128_shl(mag, -sh);
    return sign | (u16)(((lsb + 24) << 10) + (int)v.lo);
  }
  u16 q = 0;
  int g = 0, s = sticky;
  if (sh >= bl) {
    if (sh == bl) {
      g = u128_bit(mag, sh - 1);
      s |= u128_low_nonzero(mag, sh - 1);
    } else {
      s = 1;
    }
  } else {
    u64 qv = 0;
    for (int i = sh; i < bl; i++)
      qv |= (u64)u128_bit(mag, i) << (i - sh);
    q = (u16)qv;
    if (sh > 0) {
      g = u128_bit(mag, sh - 1);
      s |= u128_low_nonzero(mag, sh - 1);
    }
  }
  int up = g && (s || (q & 1));
  u32 h = (u32)(lsb + 24) * 1024u + (u32)q + (u32)up;
  return sign | (h >= 0x7C00u ? 0x7C00u : (u16)h);
}

static u16 ref_round16(u16 sign, u64 mag, int exp, int sticky) {
  return ref_round16_u128(sign, u128_from(mag), exp, sticky);
}

static void ref_dec16(u16 x, u32 *m, int *e) {
  u32 ex = (x >> 10) & 31, fr = x & 1023;
  *m = ex ? (fr | 1024) : fr;
  *e = ex ? (int)ex - 25 : -24;
}

static u16 ref_from_f32(u32 b) {
  u16 s = (u16)((b >> 16) & 0x8000);
  int ex = (int)((b >> 23) & 0xFF);
  u32 fr = b & 0x7FFFFF;
  if (ex == 0xFF) return fr ? (s | 0x7E00 | (u16)(fr >> 13)) : (s | 0x7C00);
  if (ex == 0) return fr ? ref_round16(s, fr, -149, 0) : s;
  return ref_round16(s, fr | 0x800000u, ex - 150, 0);
}

static u16 ref_from_f64(u64 b) {
  u16 s = (u16)((b >> 48) & 0x8000);
  int ex = (int)((b >> 52) & 0x7FF);
  u64 fr = b & 0xFFFFFFFFFFFFFull;
  if (ex == 0x7FF) return fr ? (s | 0x7E00 | (u16)(fr >> 42)) : (s | 0x7C00);
  if (ex == 0) return fr ? ref_round16(s, fr, -1074, 0) : s;
  return ref_round16(s, fr | (1ull << 52), ex - 1075, 0);
}

static u16 ref_from_f80(u64 m, u16 se) {
  u16 s = se & 0x8000;
  int ex = se & 0x7FFF;
  int j = (int)(m >> 63);
  u64 fr = m & 0x7FFFFFFFFFFFFFFFull;
  if (ex == 0x7FFF) return (j && fr == 0) ? (s | 0x7C00) : (s | 0x7E00 | (u16)(fr >> 53));
  if (ex == 0) return m ? ref_round16(s, m, -16445, 0) : s;
  if (!j) return s | 0x7E00;
  return ref_round16(s, m, ex - 16446, 0);
}

static u16 ref_from_i64(i64 v) {
  if (v == 0) return 0;
  if (v < 0) return ref_round16(0x8000, (u64)0 - (u64)v, 0, 0);
  return ref_round16(0, (u64)v, 0, 0);
}

static u16 ref_from_u64(u64 v) {
  return v == 0 ? 0 : ref_round16(0, v, 0, 0);
}

static u32 ref_to_f32(u16 h) {
  u32 s = (u32)(h & 0x8000) << 16;
  u32 ex = (h >> 10) & 31, fr = h & 1023;
  if (ex == 31) return fr ? (s | 0x7FC00000u | (fr << 13)) : (s | 0x7F800000u);
  if (ex == 0) {
    if (!fr) return s;
    int e = -24;
    while (fr < 1024) { fr <<= 1; e--; }
    return s | ((u32)(e + 137) << 23) | ((fr & 1023) << 13);
  }
  return s | ((ex + 112) << 23) | (fr << 13);
}

static u16 ref_add(u16 a, u16 b) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  u16 sa = a & 0x8000, sb = b & 0x8000;
  if (ref_isinf16(a)) return (ref_isinf16(b) && sa != sb) ? 0xFE00 : a;
  if (ref_isinf16(b)) return b;
  u32 ma, mb; int ea, eb;
  ref_dec16(a, &ma, &ea);
  ref_dec16(b, &mb, &eb);
  i64 x = (i64)ma << (ea + 24);
  i64 y = (i64)mb << (eb + 24);
  i64 s = (sa ? -x : x) + (sb ? -y : y);
  if (s == 0) return sa & sb;
  return ref_round16(s < 0 ? 0x8000 : 0, s < 0 ? (u64)(-s) : (u64)s, -24, 0);
}

static u16 ref_sub(u16 a, u16 b) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  return ref_add(a, b ^ 0x8000);
}

static u16 ref_mul(u16 a, u16 b) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  u16 sr = (a ^ b) & 0x8000;
  if (ref_isinf16(a) || ref_isinf16(b))
    return (ref_iszero16(a) || ref_iszero16(b)) ? 0xFE00 : (sr | 0x7C00);
  if (ref_iszero16(a) || ref_iszero16(b)) return sr;
  u32 ma, mb; int ea, eb;
  ref_dec16(a, &ma, &ea);
  ref_dec16(b, &mb, &eb);
  return ref_round16(sr, (u64)ma * mb, ea + eb, 0);
}

// Long division producing exact quotient bit-by-bit (independent from u64 hardware divide).
static u16 ref_div(u16 a, u16 b) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  u16 sr = (a ^ b) & 0x8000;
  if (ref_isinf16(a)) return ref_isinf16(b) ? 0xFE00 : (sr | 0x7C00);
  if (ref_isinf16(b)) return sr;
  if (ref_iszero16(b)) return ref_iszero16(a) ? 0xFE00 : (sr | 0x7C00);
  if (ref_iszero16(a)) return sr;
  u32 ma, mb; int ea, eb;
  ref_dec16(a, &ma, &ea);
  ref_dec16(b, &mb, &eb);
  u64 n = (u64)ma << 40; // the quotient has at least 29 bits
  return ref_round16(sr, n / mb, ea - eb - 40, n % mb != 0);
}

// Exact binary search sqrt on integer grid (independent from digit-by-digit isqrt64).
static u16 ref_sqrt(u16 a) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_iszero16(a)) return a;
  if (a & 0x8000) return 0xFE00;
  if (ref_isinf16(a)) return 0x7C00;
  u32 ma; int ea;
  ref_dec16(a, &ma, &ea);
  int sh = 46 + (ea & 1); // rad < 2^58, fits in u64; root ~ 2^23..2^29
  u64 rad = (u64)ma << sh;
  u64 lo = 0, hi = 1ull << 30;
  while (lo + 1 < hi) {
    u64 mid = lo + ((hi - lo) >> 1);
    if (mid * mid <= rad) lo = mid; else hi = mid;
  }
  return ref_round16(0, lo, (ea - sh) / 2, lo * lo != rad);
}

// Exact binary fmod using units of 2^-24.
static u16 ref_frem(u16 a, u16 b) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  if (ref_isinf16(a) || ref_iszero16(b)) return 0xFE00;
  if (ref_iszero16(a) || ref_isinf16(b)) return a;
  u32 ma, mb; int ea, eb;
  ref_dec16(a, &ma, &ea);
  ref_dec16(b, &mb, &eb);
  u64 x = (u64)ma << (ea + 24);
  u64 y = (u64)mb << (eb + 24);
  if (x >= y) {
    int k = 0;
    while ((y << k) <= (x >> 1)) k++;
    while (k >= 0) {
      if (x >= (y << k)) x -= (y << k);
      k--;
    }
  }
  if (x == 0) return a & 0x8000;
  return ref_round16(a & 0x8000, x, -24, 0);
}

// Exact FMA using exact 128-bit integers in units of 2^-48 (zero approximation!).
static u16 ref_fma(u16 a, u16 b, u16 c) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isnan16(b)) return b | 0x200;
  if (ref_isnan16(c)) return c | 0x200;
  u16 sp = (a ^ b) & 0x8000, sc = c & 0x8000;
  if ((ref_isinf16(a) && ref_iszero16(b)) || (ref_isinf16(b) && ref_iszero16(a))) return 0xFE00;
  if (ref_isinf16(a) || ref_isinf16(b))
    return (ref_isinf16(c) && sp != sc) ? 0xFE00 : (sp | 0x7C00);
  if (ref_isinf16(c)) return c;
  u32 ma, mb, mc; int ea, eb, ec;
  ref_dec16(a, &ma, &ea);
  ref_dec16(b, &mb, &eb);
  ref_dec16(c, &mc, &ec);
  u128 p = u128_shl(u128_from((u64)ma * mb), ea + eb + 48);
  u128 k = u128_shl(u128_from((u64)mc), ec + 48);
  if (u128_zero(p) && u128_zero(k)) return sp & sc;
  if (sp == sc) return ref_round16_u128(sp, u128_add(p, k), -48, 0);
  if (u128_ge(p, k)) {
    u128 d = u128_sub(p, k);
    return u128_zero(d) ? 0x0000 : ref_round16_u128(sp, d, -48, 0);
  }
  return ref_round16_u128(sc, u128_sub(k, p), -48, 0);
}

// Exact rounding using units of 2^-24 (integer part = x >> 24, frac part = x & ((1<<24)-1)).
static u16 ref_round_op(u16 a, int mode) {
  if (ref_isnan16(a)) return a | 0x200;
  if (ref_isinf16(a) || ref_iszero16(a)) return a;
  u16 s = a & 0x8000;
  u32 ma; int ea;
  ref_dec16(a, &ma, &ea);
  u64 x = (u64)ma << (ea + 24);
  u64 ip = x >> 24;
  u64 fp = x & ((1ull << 24) - 1);
  if (fp == 0) return a;
  int up = 0;
  if (mode == 0) up = s != 0;                        // floor
  else if (mode == 1) up = s == 0;                   // ceil
  else if (mode == 2) up = 0;                        // trunc
  else if (mode == 3) up = fp > (1ull << 23) || (fp == (1ull << 23) && (ip & 1)); // roundeven
  else up = fp >= (1ull << 23);                      // round
  ip += (u64)up;
  return ip == 0 ? s : ref_round16(s, ip, 0, 0);
}

static u16 ref_minmax(u16 a, u16 b, int is_max, int prop_nan) {
  int na = ref_isnan16(a), nb = ref_isnan16(b);
  if (prop_nan) {
    if (na) return a | 0x200;
    if (nb) return b | 0x200;
  } else {
    if (na && nb) return a | 0x200;
    if (na) return b;
    if (nb) return a;
  }
  int ka = (a & 0x8000) ? (int)(a ^ 0xFFFF) : (int)(a ^ 0x8000);
  int kb = (b & 0x8000) ? (int)(b ^ 0xFFFF) : (int)(b ^ 0x8000);
  return (is_max ? ka > kb : ka < kb) ? a : b;
}

// ---- independent bfloat16 reference -------------------------------------------
static u16 ref_round_bf16(u16 sign, u64 mag, int exp, int sticky) {
  if (mag == 0) return sign;
  int bl = 64 - __builtin_clzll(mag);
  int top = exp + bl - 1;
  if (top > 127) return sign | 0x7F80;
  int lsb = top - 7;
  if (lsb < -133) lsb = -133;
  int sh = lsb - exp;
  if (sh < 0) return sign | (u16)(((lsb + 133) << 7) + (int)(mag << -sh));
  u16 q = 0; int g = 0, s = sticky;
  if (sh >= bl) {
    if (sh == bl) { g = (int)((mag >> (sh - 1)) & 1); s |= (sh > 1 && (mag & ((1ull << (sh - 1)) - 1)) != 0); }
    else s = 1;
  } else {
    q = (u16)(mag >> sh);
    if (sh > 0) { g = (int)((mag >> (sh - 1)) & 1); s |= (sh > 1 && (mag & ((1ull << (sh - 1)) - 1)) != 0); }
  }
  int up = g && (s || (q & 1));
  u32 r = (u32)(lsb + 133) * 128u + (u32)q + (u32)up;
  return sign | (r >= 0x7F80u ? 0x7F80u : (u16)r);
}
static u16 ref_bf16_from_f32(u32 b) {
  u16 s = (u16)((b >> 16) & 0x8000);
  int ex = (int)((b >> 23) & 0xFF);
  u32 fr = b & 0x7FFFFF;
  if (ex == 0xFF) return fr ? ((u16)(b >> 16) | 0x0040) : (u16)(b >> 16);
  if (ex == 0) return fr ? ref_round_bf16(s, fr, -149, 0) : s;
  return ref_round_bf16(s, fr | 0x800000u, ex - 150, 0);
}
static u16 ref_bf16_from_f64(u64 b) {
  u16 s = (u16)((b >> 48) & 0x8000);
  int ex = (int)((b >> 52) & 0x7FF);
  u64 fr = b & 0xFFFFFFFFFFFFFull;
  if (ex == 0x7FF) return fr ? (s | 0x7FC0 | (u16)(fr >> 45)) : (s | 0x7F80);
  if (ex == 0) return fr ? ref_round_bf16(s, fr, -1074, 0) : s;
  return ref_round_bf16(s, fr | (1ull << 52), ex - 1075, 0);
}
static u16 ref_bf16_from_f80(u64 m, u16 se) {
  u16 s = se & 0x8000;
  int ex = se & 0x7FFF;
  int j = (int)(m >> 63);
  u64 fr = m & 0x7FFFFFFFFFFFFFFFull;
  if (ex == 0x7FFF) return (j && fr == 0) ? (s | 0x7F80) : (s | 0x7FC0 | (u16)(fr >> 56));
  if (ex == 0) return m ? ref_round_bf16(s, m, -16445, 0) : s;
  if (!j) return s | 0x7FC0;
  return ref_round_bf16(s, m, ex - 16446, 0);
}

// ---- functions under test (noinline so the optimizer cannot fold them) ---------
NI static _Float16 t_from_f32(float x) { return (_Float16)x; }
NI static _Float16 t_from_f64(double x) { return (_Float16)x; }
NI static _Float16 t_from_f80(long double x) { return (_Float16)x; }
NI static _Float16 t_from_i8(i8 x) { return (_Float16)x; }
NI static _Float16 t_from_u8(u8 x) { return (_Float16)x; }
NI static _Float16 t_from_i16(i16 x) { return (_Float16)x; }
NI static _Float16 t_from_u16(u16 x) { return (_Float16)x; }
NI static _Float16 t_from_i32(i32 x) { return (_Float16)x; }
NI static _Float16 t_from_u32(u32 x) { return (_Float16)x; }
NI static _Float16 t_from_i64(i64 x) { return (_Float16)x; }
NI static _Float16 t_from_u64(u64 x) { return (_Float16)x; }
NI static float t_to_f32(_Float16 h) { return (float)h; }
NI static double t_to_f64(_Float16 h) { return (double)h; }
NI static i32 t_to_i32(_Float16 h) { return (i32)h; }
NI static u32 t_to_u32(_Float16 h) { return (u32)h; }
NI static i64 t_to_i64(_Float16 h) { return (i64)h; }
NI static u64 t_to_u64(_Float16 h) { return (u64)h; }
NI static _Float16 t_neg(_Float16 a) { return -a; }
NI static _Float16 t_abs(_Float16 a) { return __builtin_fabsf16(a); }
NI static _Float16 t_copysign(_Float16 a, _Float16 b) { return __builtin_copysignf16(a, b); }
NI static _Float16 t_add(_Float16 a, _Float16 b) { return a + b; }
NI static _Float16 t_sub(_Float16 a, _Float16 b) { return a - b; }
NI static _Float16 t_mul(_Float16 a, _Float16 b) { return a * b; }
NI static _Float16 t_div(_Float16 a, _Float16 b) { return a / b; }
NI static _Float16 t_sqrt(_Float16 a) { return __builtin_sqrtf16(a); }
#if __has_builtin(__builtin_fmodf16)
NI static _Float16 t_frem(_Float16 a, _Float16 b) { return __builtin_fmodf16(a, b); }
#endif
#if __has_builtin(__builtin_fmaf16)
NI static _Float16 t_fma(_Float16 a, _Float16 b, _Float16 c) { return __builtin_fmaf16(a, b, c); }
#endif
NI static _Float16 t_floor(_Float16 a) { return __builtin_floorf16(a); }
NI static _Float16 t_ceil(_Float16 a) { return __builtin_ceilf16(a); }
NI static _Float16 t_trunc(_Float16 a) { return __builtin_truncf16(a); }
NI static _Float16 t_rint(_Float16 a) { return __builtin_rintf16(a); }
_Float16 llvm_nearbyint_f16(_Float16) __asm__("llvm.nearbyint.f16");
NI static _Float16 t_nearbyint(_Float16 a) { return llvm_nearbyint_f16(a); }
NI static _Float16 t_round(_Float16 a) { return __builtin_roundf16(a); }
NI static _Float16 t_roundeven(_Float16 a) { return __builtin_roundevenf16(a); }
NI static _Float16 t_minnum(_Float16 a, _Float16 b) { return __builtin_elementwise_min(a, b); }
NI static _Float16 t_maxnum(_Float16 a, _Float16 b) { return __builtin_elementwise_max(a, b); }
#if __has_builtin(__builtin_elementwise_minimum)
NI static _Float16 t_minimum(_Float16 a, _Float16 b) { return __builtin_elementwise_minimum(a, b); }
NI static _Float16 t_maximum(_Float16 a, _Float16 b) { return __builtin_elementwise_maximum(a, b); }
#elif !defined(NO_IR_MINMAX)
_Float16 ir_minimum_f16(_Float16, _Float16) __asm__("llvm.minimum.f16");
_Float16 ir_maximum_f16(_Float16, _Float16) __asm__("llvm.maximum.f16");
NI static _Float16 t_minimum(_Float16 a, _Float16 b) { return ir_minimum_f16(a, b); }
NI static _Float16 t_maximum(_Float16 a, _Float16 b) { return ir_maximum_f16(a, b); }
#endif
NI static _Float16 t_at_add(_Atomic _Float16 *p, _Float16 v) { return __c11_atomic_fetch_add(p, v, 5); }
NI static _Float16 t_at_sub(_Atomic _Float16 *p, _Float16 v) { return __c11_atomic_fetch_sub(p, v, 5); }
NI static void t_v4_add(v4f16 *r, const v4f16 *a, const v4f16 *b) { *r = *a + *b; } /* by value: refused, see badactor/6.1 */
NI static v8f16 t_v8_mul(v8f16 a, v8f16 b) { return a * b; }
NI static v16f16 t_v16_div(v16f16 a, v16f16 b) { return a / b; }
NI static v8f16 t_v8_neg(v8f16 a) { return -a; }
NI static v8f16 t_v8_abs(v8f16 a) { return __builtin_elementwise_abs(a); }
// The bits go between functions as integers: without SSE2 LLVM cannot return a __bf16 (the pass refuses it).
#define BF_BITS(x) ({ __bf16 v_ = (x); u16 h_; memcpy(&h_, &v_, 2); h_; })
NI static u16 t_bf_from_f32(float x) { return BF_BITS((__bf16)x); }
NI static u16 t_bf_from_f64(double x) { return BF_BITS((__bf16)x); }
NI static u16 t_bf_from_f80(long double x) { return BF_BITS((__bf16)x); }
NI static float t_bf_to_f32(u16 b) { __bf16 v; memcpy(&v, &b, 2); return (float)v; }
NI static u16 t_bf_neg(u16 b) { __bf16 v; memcpy(&v, &b, 2); return BF_BITS(-v); }

static int errs = 0;
static void fail16(const char *op, u32 a, u32 b, u32 c, u16 got, u16 want) {
  if (errs < 20)
    printf("FAIL %s(%x, %x, %x): got %04x, want %04x\n", op, a, b, c, got, want);
  errs++;
}
static void fail32(const char *op, u32 a, u32 got, u32 want) {
  if (errs < 20)
    printf("FAIL %s(%04x): got %08x, want %08x\n", op, a, got, want);
  errs++;
}

static u64 rng_state = 0x9E3779B97F4A7C15ull;
static u64 rng(void) {
  u64 x = rng_state;
  x ^= x >> 12; x ^= x << 25; x ^= x >> 27;
  rng_state = x;
  return x * 0x2545F4914F6CDD1Dull;
}

static void pick_halves(u16 *out, int count) {
  int n = 0;
  // Special, subnormal boundary, normal boundary, max, inf, NaN patterns first.
  static const u16 base[] = {0x0000, 0x0001, 0x0002, 0x0003, 0x03fe, 0x03ff, 0x0400, 0x0401,
                             0x3555, 0x3800, 0x3801, 0x3bff, 0x3c00, 0x3c01, 0x3c02, 0x3c03,
                             0x3fff, 0x4000, 0x4001, 0x4100, 0x4200, 0x43ff, 0x4400, 0x4600,
                             0x63ff, 0x6400, 0x6800, 0x6801, 0x7bfe, 0x7bff, 0x7c00, 0x7c01,
                             0x7d55, 0x7dff, 0x7e00, 0x7e01, 0x7fff};
  for (int i = 0; i < (int)(sizeof(base) / sizeof(base[0])) && n < count; i++) {
    out[n++] = base[i];
    if (n < count) out[n++] = base[i] | 0x8000;
  }
  while (n < count) out[n++] = (u16)(rng() & 0xFFFF);
}

static void check_unary_all(void) {
  for (u32 i = 0; i < 65536; i++) {
    u16 h = (u16)i;
    _Float16 x = hval(h);
    u16 g;
#ifdef DIRECT_HALF // -Xclang -ffloat16-excess-precision=none: operations on half itself, as Rust writes them
    u16 n = h ^ 0x8000;
#else
    // Without AVX512-FP16 clang writes -x as fpext, fneg, fptrunc, so vcvtph2ps quiets a signalling NaN natively too.
    u16 n = (h ^ 0x8000) | (ref_isnan16(h) ? 0x200 : 0);
#endif
    g = hbits(t_neg(x)); if (g != n) fail16("fneg", h, 0, 0, g, n);
    g = hbits(t_abs(x)); if (g != (h & 0x7FFF)) fail16("fabs", h, 0, 0, g, h & 0x7FFF);
    g = hbits(t_sqrt(x)); if (g != ref_sqrt(h)) fail16("sqrt", h, 0, 0, g, ref_sqrt(h));
    g = hbits(t_floor(x)); if (g != ref_round_op(h, 0)) fail16("floor", h, 0, 0, g, ref_round_op(h, 0));
    g = hbits(t_ceil(x)); if (g != ref_round_op(h, 1)) fail16("ceil", h, 0, 0, g, ref_round_op(h, 1));
    g = hbits(t_trunc(x)); if (g != ref_round_op(h, 2)) fail16("trunc", h, 0, 0, g, ref_round_op(h, 2));
    g = hbits(t_rint(x)); if (g != ref_round_op(h, 3)) fail16("rint", h, 0, 0, g, ref_round_op(h, 3));
    g = hbits(t_nearbyint(x)); if (g != ref_round_op(h, 3)) fail16("nearbyint", h, 0, 0, g, ref_round_op(h, 3));
    g = hbits(t_roundeven(x)); if (g != ref_round_op(h, 3)) fail16("roundeven", h, 0, 0, g, ref_round_op(h, 3));
    g = hbits(t_round(x)); if (g != ref_round_op(h, 4)) fail16("round", h, 0, 0, g, ref_round_op(h, 4));
    u32 wf = ref_to_f32(h), gf = fbits(t_to_f32(x));
    if (gf != wf) fail32("half->f32", h, gf, wf);
    if (!ref_isnan16(h)) {
      double wd = (double)fval(wf), gd = t_to_f64(x);
      u64 wdb, gdb; memcpy(&wdb, &wd, 8); memcpy(&gdb, &gd, 8);
      if (gdb != wdb) fail32("half->f64", h, (u32)gdb, (u32)wdb);
      if (!ref_isinf16(h)) {
        float fv = fval(wf);
        if (fv >= -2147483648.0f && fv < 2147483648.0f) {
          i32 wi = (i32)fv, gi = t_to_i32(x);
          if (gi != wi) fail32("half->i32", h, (u32)gi, (u32)wi);
          i64 wl = (i64)fv, gl = t_to_i64(x);
          if (gl != wl) fail32("half->i64", h, (u32)gl, (u32)wl);
        }
        if (fv >= 0.0f && fv <= 65504.0f) {
          u32 wu = (u32)fv, gu = t_to_u32(x);
          if (gu != wu) fail32("half->u32", h, gu, wu);
          u64 wul = (u64)fv, gul = t_to_u64(x);
          if (gul != wul) fail32("half->u64", h, (u32)gul, (u32)wul);
        }
      }
    }
  }
}

static void check_conversions(void) {
  // f32 dense + edges (around every binary16 exponent and midpoint)
  static const u32 f32_edges[] = {0x00000000u, 0x80000000u, 0x00000001u, 0x007fffffu, 0x00800000u,
                                  0x32ffffffu, 0x33000000u, 0x33000001u, 0x337fffffu, 0x33800000u,
                                  0x387ff000u, 0x387ff001u, 0x387fffffu, 0x38800000u, 0x3f800fffu,
                                  0x3f801000u, 0x3f801001u, 0x3f803000u, 0x477fefffu, 0x477ff000u,
                                  0x477fffffu, 0x47800000u, 0x7f7fffffu, 0x7f800000u, 0xff800000u,
                                  0x7f800001u, 0x7fc00000u, 0x7fffffffu, 0xff800001u, 0xffffffffu,
                                  /* halfway between two bfloats, the even one below and above */
                                  0x3f808000u, 0x3f818000u, 0xbf808000u, 0x00008000u, 0x00018000u, 0x7f7f8000u};
  for (int i = 0; i < (int)(sizeof(f32_edges) / sizeof(f32_edges[0])); i++) {
    u32 b = f32_edges[i];
    u16 g = hbits(t_from_f32(fval(b))), w = ref_from_f32(b);
    if (g != w) fail16("f32->half", b, 0, 0, g, w);
    u16 gb = t_bf_from_f32(fval(b)), wb = ref_bf16_from_f32(b);
    if (gb != wb) fail16("f32->bf16", b, 0, 0, gb, wb);
  }
  for (int i = 0; i < 200000; i++) {
    u32 b = (u32)rng();
    u16 g = hbits(t_from_f32(fval(b))), w = ref_from_f32(b);
    if (g != w) fail16("f32->half", b, 0, 0, g, w);
    u16 gb = t_bf_from_f32(fval(b)), wb = ref_bf16_from_f32(b);
    if (gb != wb) fail16("f32->bf16", b, 0, 0, gb, wb);
  }
  // f64 edges + dense (including double-rounding killers around every half tie)
  static const u64 f64_edges[] = {0x0000000000000000ull, 0x8000000000000000ull, 0x0000000000000001ull,
                                  0x3e5fffffffffffffull, 0x3e60000000000000ull, 0x3e60000000000001ull,
                                  0x3f0ffefffe000000ull, 0x3f0ffe0000000000ull, 0x3f0ffe0000000001ull,
                                  0x3ff001ffffffffffull, 0x3ff0020000000000ull, 0x3ff0020000000001ull,
                                  0x3ff0060000000000ull, 0x40effdffffffffffull, 0x40effe0000000000ull,
                                  0x40effe0000000001ull, 0x7fefffffffffffffull, 0x7ff0000000000000ull,
                                  0xfff0000000000000ull, 0x7ff0000000000001ull, 0xfff4040000000000ull};
  for (int i = 0; i < (int)(sizeof(f64_edges) / sizeof(f64_edges[0])); i++) {
    u64 b = f64_edges[i];
    u16 g = hbits(t_from_f64(dval(b))), w = ref_from_f64(b);
    if (g != w) fail16("f64->half", (u32)(b >> 32), (u32)b, 0, g, w);
    u16 gb = t_bf_from_f64(dval(b)), wb = ref_bf16_from_f64(b);
    if (gb != wb) fail16("f64->bf16", (u32)(b >> 32), (u32)b, 0, gb, wb);
  }
  for (int e = 990; e <= 1042; e++) {
    for (int f = 0; f < 4096; f += 7) {
      for (int d = -1; d <= 1; d++) {
        u64 b = ((u64)e << 52) | ((u64)(f & 2047) << 41);
        b += (u64)(i64)d;
        if (d == 0) b |= (rng() & 1);
        u16 g = hbits(t_from_f64(dval(b))), w = ref_from_f64(b);
        if (g != w) fail16("f64->half", (u32)(b >> 32), (u32)b, 0, g, w);
      }
    }
  }
  // x86_fp80 edges + dense
  static const struct { u64 m; u16 se; } f80_edges[] = {
      {0, 0}, {0, 0x8000}, {1, 0}, {0x8000000000000000ull, 0x3FFF - 25},
      {0x8000000000000001ull, 0x3FFF - 25}, {0x8000000000000000ull, 0x3FFF - 14},
      {0x8010000000000000ull, 0x3FFF}, {0x8010000000000001ull, 0x3FFF},
      {0x8030000000000000ull, 0x3FFF}, {0xFFF8000000000000ull, 0x3FFF + 15},
      {0xFFF7FFFFFFFFFFFFull, 0x3FFF + 15}, {0xFFF8000000000001ull, 0x3FFF + 15},
      {0x8000000000000000ull, 0x7FFF}, {0x8000000000000000ull, 0xFFFF},
      {0x8000000000000001ull, 0x7FFF}, {0xC020000000000000ull, 0xFFFF},
      {0x0000000000000000ull, 0x7FFF}, // pseudo-infinity
      {0x4000000000000000ull, 0x3FFF}, // unnormal
  };
  for (int i = 0; i < (int)(sizeof(f80_edges) / sizeof(f80_edges[0])); i++) {
    u64 m = f80_edges[i].m; u16 se = f80_edges[i].se;
    u16 g = hbits(t_from_f80(ldval(m, se))), w = ref_from_f80(m, se);
    if (g != w) fail16("f80->half", se, (u32)(m >> 32), (u32)m, g, w);
    u16 gb = t_bf_from_f80(ldval(m, se)), wb = ref_bf16_from_f80(m, se);
    if (gb != wb) fail16("f80->bf16", se, (u32)(m >> 32), (u32)m, gb, wb);
  }
  for (int e = 0x3FFF - 27; e <= 0x3FFF + 17; e++) {
    for (int k = 0; k < 256; k++) {
      u64 m = 0x8000000000000000ull | ((u64)(k & 255) << 55) | (k & 1 ? 1ull : 0ull);
      u16 se = (u16)(e | ((k & 2) ? 0x8000 : 0));
      u16 g = hbits(t_from_f80(ldval(m, se))), w = ref_from_f80(m, se);
      if (g != w) fail16("f80->half", se, (u32)(m >> 32), (u32)m, g, w);
    }
  }
  // All integer widths to half
  for (int x = -128; x <= 127; x++) {
    u16 g = hbits(t_from_i8((i8)x)), w = ref_from_i64((i64)x);
    if (g != w) fail16("i8->half", (u32)x, 0, 0, g, w);
  }
  for (u32 x = 0; x <= 255; x++) {
    u16 g = hbits(t_from_u8((u8)x)), w = ref_from_u64((u64)x);
    if (g != w) fail16("u8->half", x, 0, 0, g, w);
  }
  for (i32 x = -32768; x <= 32767; x += 1) {
    u16 g = hbits(t_from_i16((i16)x)), w = ref_from_i64((i64)x);
    if (g != w) fail16("i16->half", (u32)x, 0, 0, g, w);
  }
  for (u32 x = 0; x <= 65535; x += 1) {
    u16 g = hbits(t_from_u16((u16)x)), w = ref_from_u64((u64)x);
    if (g != w) fail16("u16->half", x, 0, 0, g, w);
  }
  for (i32 x = -66000; x <= 66000; x += 1) {
    u16 g = hbits(t_from_i32(x)), w = ref_from_i64((i64)x);
    if (g != w) fail16("i32->half", (u32)x, 0, 0, g, w);
    if (x >= 0) {
      g = hbits(t_from_u32((u32)x)); w = ref_from_u64((u64)x);
      if (g != w) fail16("u32->half", (u32)x, 0, 0, g, w);
    }
    g = hbits(t_from_i64((i64)x)); w = ref_from_i64((i64)x);
    if (g != w) fail16("i64->half", (u32)x, 0, 0, g, w);
    if (x >= 0) {
      g = hbits(t_from_u64((u64)x)); w = ref_from_u64((u64)x);
      if (g != w) fail16("u64->half", (u32)x, 0, 0, g, w);
    }
  }
  static const u64 u64_edges[] = {0ull, 65519ull, 65520ull, 65535ull, 65536ull,
                                  (1ull << 31) - 1, 1ull << 31, (1ull << 32) - 1, 1ull << 32,
                                  (1ull << 53), (1ull << 63) - 1, 1ull << 63, ~0ull};
  for (int i = 0; i < (int)(sizeof(u64_edges) / sizeof(u64_edges[0])); i++) {
    u64 u = u64_edges[i];
    u16 g = hbits(t_from_u64(u)), w = ref_from_u64(u);
    if (g != w) fail16("u64->half", (u32)(u >> 32), (u32)u, 0, g, w);
    i64 s = (i64)u;
    g = hbits(t_from_i64(s)); w = ref_from_i64(s);
    if (g != w) fail16("i64->half", (u32)(u >> 32), (u32)u, 0, g, w);
  }
  // Extra bfloat checks
  for (u32 i = 0; i < 65536; i++) {
    u16 b = (u16)i;
    u16 gn = t_bf_neg(b);
    // clang writes -x as fpext, fneg, fptrunc, and vcvtneps2bf16 quiets a signalling NaN natively too
    u16 quiet = (b & 0x7FFF) > 0x7F80 ? 0x40 : 0;
    if (gn != ((b ^ 0x8000) | quiet)) fail16("bf16 neg", b, 0, 0, gn, (b ^ 0x8000) | quiet);
    u32 gf = fbits(t_bf_to_f32(b));
    // a float returned in st(0) was loaded into the x87 unit, which quiets it
    if (gf != ((u32)(b | quiet) << 16)) fail32("bf16->f32", b, gf, (u32)(b | quiet) << 16);
  }
}

static void check_pairs(int count, int all_ops) {
  static u16 set[4096];
  pick_halves(set, count);
  for (int i = 0; i < count; i++) {
    u16 a = set[i];
    _Float16 ha = hval(a);
    for (int j = 0; j < count; j++) {
      u16 b = set[j];
      _Float16 hb = hval(b);
      u16 g, w;
      g = hbits(t_add(ha, hb)); w = ref_add(a, b); if (g != w) fail16("add", a, b, 0, g, w);
      g = hbits(t_sub(ha, hb)); w = ref_sub(a, b); if (g != w) fail16("sub", a, b, 0, g, w);
      g = hbits(t_mul(ha, hb)); w = ref_mul(a, b); if (g != w) fail16("mul", a, b, 0, g, w);
      g = hbits(t_div(ha, hb)); w = ref_div(a, b); if (g != w) fail16("div", a, b, 0, g, w);
      if (all_ops) {
        g = hbits(t_copysign(ha, hb)); w = (a & 0x7FFF) | (b & 0x8000);
        if (g != w) fail16("copysign", a, b, 0, g, w);
#if __has_builtin(__builtin_fmodf16)
        g = hbits(t_frem(ha, hb)); w = ref_frem(a, b); if (g != w) fail16("frem", a, b, 0, g, w);
#endif
        g = hbits(t_minnum(ha, hb)); w = ref_minmax(a, b, 0, 0); if (g != w) fail16("minnum", a, b, 0, g, w);
        g = hbits(t_maxnum(ha, hb)); w = ref_minmax(a, b, 1, 0); if (g != w) fail16("maxnum", a, b, 0, g, w);
#if __has_builtin(__builtin_elementwise_minimum) || !defined(NO_IR_MINMAX)
        g = hbits(t_minimum(ha, hb)); w = ref_minmax(a, b, 0, 1); if (g != w) fail16("minimum", a, b, 0, g, w);
        g = hbits(t_maximum(ha, hb)); w = ref_minmax(a, b, 1, 1); if (g != w) fail16("maximum", a, b, 0, g, w);
#endif
      }
    }
  }
}

static void check_fma_atomics_vectors(void) {
#if __has_builtin(__builtin_fmaf16)
  u16 set[48];
  pick_halves(set, 48);
  static const u16 ends[] = {0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7d55, 0xfe01, 0x0400, 0x8400}; // the first 48 hold none
  memcpy(set + 40, ends, sizeof(ends));
  for (int i = 0; i < 48; i++)
    for (int j = 0; j < 48; j++)
      for (int k = 0; k < 48; k++) {
        u16 a = set[i], b = set[j], c = set[k];
        u16 g = hbits(t_fma(hval(a), hval(b), hval(c)));
        u16 w = ref_fma(a, b, c);
        if (g != w) fail16("fma", a, b, c, g, w);
      }
#endif
  // Atomic add/sub
  static const u16 ai[] = {0x0000, 0x8000, 0x3c00, 0x6800, 0x7bff, 0x7c00, 0x7c05};
  for (int i = 0; i < (int)(sizeof(ai) / sizeof(ai[0])); i++) {
    u16 m = ai[i];
    u16 old = hbits(t_at_add((_Atomic _Float16 *)&m, hval(0x3c00)));
    if (old != ai[i]) fail16("atomic_add old", ai[i], 0x3c00, 0, old, ai[i]);
    if (m != ref_add(ai[i], 0x3c00)) fail16("atomic_add new", ai[i], 0x3c00, 0, m, ref_add(ai[i], 0x3c00));
    m = ai[i];
    old = hbits(t_at_sub((_Atomic _Float16 *)&m, hval(0x7c03)));
    if (old != ai[i]) fail16("atomic_sub old", ai[i], 0x7c03, 0, old, ai[i]);
    if (m != ref_sub(ai[i], 0x7c03)) fail16("atomic_sub new", ai[i], 0x7c03, 0, m, ref_sub(ai[i], 0x7c03));
  }
  // Vectors <4>, <8>, <16>
  u16 va[16], vb[16];
  pick_halves(va, 16);
  pick_halves(vb, 16);
  v4f16 a4, b4, r4; memcpy(&a4, va, 8); memcpy(&b4, vb, 8);
  t_v4_add(&r4, &a4, &b4);
  u16 v4[4]; memcpy(v4, &r4, 8);
  for (int i = 0; i < 4; i++) {
    u16 g = v4[i], w = ref_add(va[i], vb[i]);
    if (g != w) fail16("v4add", va[i], vb[i], 0, g, w);
  }
  v8f16 a8, b8, r8; memcpy(&a8, va, 16); memcpy(&b8, vb, 16);
  r8 = t_v8_mul(a8, b8);
  for (int i = 0; i < 8; i++) {
    u16 g = hbits(r8[i]), w = ref_mul(va[i], vb[i]);
    if (g != w) fail16("v8mul", va[i], vb[i], 0, g, w);
  }
  r8 = t_v8_neg(a8);
  for (int i = 0; i < 8; i++)
    if (hbits(r8[i]) != (va[i] ^ 0x8000)) fail16("v8neg", va[i], 0, 0, hbits(r8[i]), va[i] ^ 0x8000);
  r8 = t_v8_abs(a8);
  for (int i = 0; i < 8; i++)
    if (hbits(r8[i]) != (va[i] & 0x7FFF)) fail16("v8abs", va[i], 0, 0, hbits(r8[i]), va[i] & 0x7FFF);
  v16f16 a16, b16, r16; memcpy(&a16, va, 32); memcpy(&b16, vb, 32);
  r16 = t_v16_div(a16, b16);
  for (int i = 0; i < 16; i++) {
    u16 g = hbits(r16[i]), w = ref_div(va[i], vb[i]);
    if (g != w) fail16("v16div", va[i], vb[i], 0, g, w);
  }
}

static void check_f32_part(u32 part, u32 count) {
  u64 start = (0x100000000ull * part) / count;
  u64 end = (0x100000000ull * (part + 1)) / count;
  for (u64 i = start; i < end; i++) {
    u32 b = (u32)i;
    u16 g = hbits(t_from_f32(fval(b))), w = ref_from_f32(b);
    if (g != w) fail16("f32_all", b, 0, 0, g, w);
  }
}

int main(int argc, char **argv) {
  if (argc >= 4 && strcmp(argv[1], "f32") == 0) {
    u32 part = (u32)strtoul(argv[2], 0, 10);
    u32 count = (u32)strtoul(argv[3], 0, 10);
    if (count == 0 || part >= count) { printf("bad part/count\n"); return 2; }
    check_f32_part(part, count);
    printf("f32 %u/%u errors: %d\n", part, count, errs);
    return errs != 0;
  }
  if (argc >= 2 && strcmp(argv[1], "pairs4096") == 0) {
    check_pairs(4096, 0);
    printf("pairs4096 errors: %d\n", errs);
    return errs != 0;
  }
  int quick = (argc >= 2 && strcmp(argv[1], "quick") == 0);
  check_unary_all();
  check_conversions();
  check_pairs(512, 1);
  check_fma_atomics_vectors();
  if (!quick)
    check_pairs(4096, 0);
  printf("half_nosse2_ref (%s) errors: %d\n", quick ? "quick" : "all", errs);
  return errs != 0;
}
