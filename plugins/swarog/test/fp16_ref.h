// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The FP16 operations in integers, from the rules of the SDM: exact value, one rounding (rc: 0 nearest even, 1 down,
// 2 up, 3 to zero), no DAZ and no FTZ, first NaN operand quieted, default NaN 0xfe00, and a NaN addend wins over
// 0 * infinity in a fused operation. Shares no code with the lowerings.
#include <stdint.h>
typedef uint16_t u16; typedef uint32_t u32; typedef uint64_t u64; typedef int64_t i64;
typedef __int128 i128; typedef unsigned __int128 u128;
static int r_nan(u16 h) { return (h & 0x7fff) > 0x7c00; }
static int r_inf(u16 h) { return (h & 0x7fff) == 0x7c00; }
static int r_zero(u16 h) { return !(h & 0x7fff); }
// value of a finite half in units of 2^-24
static i64 r_fix(u16 h) { int e = h >> 10 & 31; i64 m = h & 1023; if (e) m = (m | 1024) << (e - 1); return h & 0x8000 ? -m : m; }
// mag * 2^exp (and a little more when sticky) to half
static u16 r_round(int neg, u128 mag, int exp, int sticky, int rc) {
  u16 s = neg ? 0x8000 : 0;
  if (!mag) return s;
  int msb = 127; while (!(mag >> msb & 1)) msb--;
  int E = msb + exp, up = rc == 2 ? !neg : rc == 1 ? neg : 0;
  if (E > 16) return s | (rc == 0 || up ? 0x7c00 : 0x7bff);
  int lsb = E - 10 < -24 ? -24 : E - 10, sh = lsb - exp;
  u128 q, rem = 0, half = 0;
  if (sh <= 0) q = mag << -sh;
  else if (sh > 126) { q = 0; rem = 1; half = 2; }
  else { q = mag >> sh; rem = mag & (((u128)1 << sh) - 1); half = (u128)1 << (sh - 1); }
  int inexact = rem || sticky, near = half && (rem > half || (rem == half && (sticky || (q & 1))));
  if (rc == 0 ? near : (up && inexact)) q++;
  u32 bits = E < -14 ? (u32)q : ((u32)(E + 14) << 10) + (u32)q;
  if (bits >= 0x7c00) return s | (rc == 0 || up ? 0x7c00 : 0x7bff);
  return s | bits;
}
static u16 r_sum(i128 v, int exp, int sa, int sb, int rc) { // sa, sb: signs of the terms, for an exact zero
  if (!v) return (sa == sb ? sa : rc == 1) ? 0x8000 : 0;
  return r_round(v < 0, v < 0 ? -(u128)v : (u128)v, exp, 0, rc);
}
#define R_NAN2(a, b) if (r_nan(a)) return a | 0x200; if (r_nan(b)) return b | 0x200
static u16 r_add(u16 a, u16 b, int rc) {
  R_NAN2(a, b);
  if (r_inf(a)) return r_inf(b) && a != b ? 0xfe00 : a;
  if (r_inf(b)) return b;
  return r_sum((i128)r_fix(a) + r_fix(b), -24, a >> 15, b >> 15, rc);
}
static u16 r_sub(u16 a, u16 b, int rc) { R_NAN2(a, b); return r_add(a, b ^ 0x8000, rc); }
static u16 r_mul(u16 a, u16 b, int rc) {
  R_NAN2(a, b);
  u16 s = (a ^ b) & 0x8000;
  if (r_inf(a) || r_inf(b)) return r_zero(a) || r_zero(b) ? 0xfe00 : s | 0x7c00;
  i64 x = r_fix(a & 0x7fff), y = r_fix(b & 0x7fff);
  return r_round(s != 0, (u128)x * y, -48, 0, rc);
}
static u16 r_div(u16 a, u16 b, int rc) {
  R_NAN2(a, b);
  u16 s = (a ^ b) & 0x8000;
  if (r_inf(a)) return r_inf(b) ? 0xfe00 : s | 0x7c00;
  if (r_inf(b)) return s;
  if (r_zero(b)) return r_zero(a) ? 0xfe00 : s | 0x7c00;
  u128 x = (u128)r_fix(a & 0x7fff) << 60, y = r_fix(b & 0x7fff);
  return r_round(s != 0, x / y, -60, x % y != 0, rc);
}
static u16 r_sqrt(u16 a, int rc) {
  if (r_nan(a)) return a | 0x200;
  if (r_zero(a)) return a;
  if (a & 0x8000) return 0xfe00;
  if (r_inf(a)) return a;
  u128 x = (u128)r_fix(a) << 80, r = 0;
  for (int i = 62; i >= 0; i--) { u128 t = r | (u128)1 << i; if (t * t <= x) r = t; }
  return r_round(0, r, -52, r * r != x, rc);
}
// (-1)^np * a * b + (-1)^nc * c; a NaN is never negated
static u16 r_fma(u16 a, u16 b, u16 c, int np, int nc, int rc) {
  R_NAN2(a, b);
  if (r_nan(c)) return c | 0x200;
  if (np) a ^= 0x8000;
  if (nc) c ^= 0x8000;
  u16 s = (a ^ b) & 0x8000;
  if (r_inf(a) || r_inf(b)) {
    if (r_zero(a) || r_zero(b) || (r_inf(c) && (c & 0x8000) != s)) return 0xfe00;
    return s | 0x7c00;
  }
  if (r_inf(c)) return c;
  return r_sum((i128)r_fix(a) * r_fix(b) + ((i128)r_fix(c) << 24), -48, s >> 15, c >> 15, rc);
}
static u16 r_fromu(int neg, u64 mag, int rc) { return r_round(neg, mag, 0, 0, rc); }
static u16 r_fromi(i64 v, int rc) { return r_fromu(v < 0, v < 0 ? -(u64)v : (u64)v, rc); }
static u16 r_fromd(u64 d, int daz, int rc) {
  int neg = d >> 63, e = d >> 52 & 2047; u64 m = d & 0xfffffffffffffull;
  if (e == 2047) return (neg ? 0x8000 : 0) | (m ? 0x7e00 | (u16)(m >> 42) : 0x7c00);
  if (!e && daz) m = 0;
  return r_round(neg, e ? m | 1ull << 52 : m, (e ? e : 1) - 1075, 0, rc);
}
static u16 r_froms(u32 f, int daz, int rc) {
  int neg = f >> 31, e = f >> 23 & 255; u32 m = f & 0x7fffff;
  if (e == 255) return (neg ? 0x8000 : 0) | (m ? 0x7e00 | (u16)(m >> 13) : 0x7c00);
  if (!e && daz) m = 0;
  return r_round(neg, e ? m | 1u << 23 : m, (e ? e : 1) - 150, 0, rc);
}
static u32 r_tof(u16 h) {
  u32 s = (u32)(h & 0x8000) << 16, e = h >> 10 & 31, m = h & 1023;
  if (e == 31) return s | 0x7f800000 | m << 13 | (m ? 0x400000 : 0);
  if (!e) { if (!m) return s; e = 1; while (!(m & 1024)) m <<= 1, e--; m &= 1023; }
  return s | (e + 112) << 23 | m << 13;
}
// half to a w-bit integer; out of range gives the integer indefinite value
static u64 r_toint(u16 h, int w, int uns, int rc) {
  u64 bad = uns ? (w == 64 ? ~0ull : (1ull << w) - 1) : 1ull << (w - 1);
  if (r_nan(h) || r_inf(h)) return bad;
  i64 v = r_fix(h & 0x7fff), q = v >> 24, rem = v & 0xffffff; int neg = h >> 15;
  if (rc == 0 ? rem > 0x800000 || (rem == 0x800000 && (q & 1)) : rem && (rc == 2 ? !neg : rc == 1 && neg)) q++;
  if (neg) q = -q;
  if (uns ? q < 0 || (w < 64 && (u64)q >> w) : w < 64 && (q < -(1ll << (w - 1)) || q >= 1ll << (w - 1))) return bad;
  return w == 64 ? (u64)q : (u64)q & ((1ull << w) - 1);
}
static int r_class(u16 h, int k) {
  int e = h >> 10 & 31, m = h & 1023, n = h >> 15;
  return (k & 1 && e == 31 && m & 512) || (k & 2 && h == 0) || (k & 4 && h == 0x8000) || (k & 8 && h == 0x7c00) || (k & 16 && h == 0xfc00) ||
         (k & 32 && !e && m) || (k & 64 && n && e < 31 && (h & 0x7fff)) || (k & 128 && e == 31 && m && !(m & 512));
}
static u16 r_min(u16 a, u16 b, int max) {
  if (r_nan(a) || r_nan(b) || (r_zero(a) && r_zero(b))) return b;
  i64 x = r_inf(a) ? (a >> 15 ? -(1ll << 50) : 1ll << 50) : r_fix(a), y = r_inf(b) ? (b >> 15 ? -(1ll << 50) : 1ll << 50) : r_fix(b);
  return (max ? x > y : x < y) ? a : b;
}
static int r_cmp(u16 a, u16 b, int p) { // predicate 0..31 of vcmpps
  int un = r_nan(a) || r_nan(b); i64 x = r_inf(a) ? (a >> 15 ? -(1ll << 50) : 1ll << 50) : r_fix(a), y = r_inf(b) ? (b >> 15 ? -(1ll << 50) : 1ll << 50) : r_fix(b);
  int lt = !un && x < y, gt = !un && x > y, eq = !un && x == y;
  switch (p & 15) { case 0: return eq; case 1: return lt; case 2: return lt | eq; case 3: return un; case 4: return !eq; case 5: return !lt; case 6: return !(lt | eq); case 7: return !un;
    case 8: return un | eq; case 9: return un | lt; case 10: return un | lt | eq; case 11: return 0; case 12: return lt | gt; case 13: return gt | eq; case 14: return gt; default: return 1; }
}
// complex: two fused steps; conj: the conjugate forms (vfc...), add 0 for the products
static void r_cplx(const u16 *a, const u16 *b, const u16 *c, int conj, int add, int rc, u16 *o) {
  u16 t0 = add ? r_fma(a[0], b[0], c[0], 0, 0, rc) : r_mul(a[0], b[0], rc), t1 = add ? r_fma(a[1], b[0], c[1], 0, 0, rc) : r_mul(a[1], b[0], rc);
  o[0] = r_fma(a[1], b[1], t0, !conj, 0, rc); o[1] = r_fma(a[0], b[1], t1, conj, 0, rc);
}
