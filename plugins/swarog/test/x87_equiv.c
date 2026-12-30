/* SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Koval contributors
 *
 * Equivalence test for SWAROG_X87=exact on 32-bit x87 targets (pentium2, i586,
 * i486, i386): compares float +, -, *, /, sqrt and mixed expressions against a
 * pure-integer IEEE-754 binary32 round-to-nearest-even reference, so the
 * reference itself never executes on x87.
 */
#ifdef SWAROG_NOLIBC /* no 32-bit headers here: declared by hand */
typedef unsigned char uint8_t;
typedef unsigned short uint16_t;
typedef unsigned int uint32_t;
typedef int int32_t;
typedef unsigned long long uint64_t;
typedef long long int64_t;
int printf(const char *, ...);
void *memcpy(void *, const void *, __SIZE_TYPE__);
#else
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#endif

#if defined(__SSE__)
#include <immintrin.h>
#endif

static uint32_t f2u(float x) {
  uint32_t u;
  memcpy(&u, &x, sizeof u);
  return u;
}
static float u2f(uint32_t u) {
  float x;
  memcpy(&x, &u, sizeof x);
  return x;
}

/* ---- Pure integer IEEE-754 binary32 reference (RNE) --------------------- */
static int is_nan_u32(uint32_t u) { return (u & 0x7fffffffu) > 0x7f800000u; }
static uint32_t qnan_u32(uint32_t u) { return u | 0x00400000u; }

/* Pack positive nonzero value m * 2^(ub_exp - 62), where MSB of m is at bit 62. */
static uint32_t round_pack_f32(uint32_t sign, int ub_exp, uint64_t m) {
  int biased = ub_exp + 127;
  if (biased <= 0) {
    int shift = 1 - biased;
    if (shift > 24)
      return sign << 31;
    uint64_t lost = m & ((1ULL << shift) - 1ULL);
    m = (m >> shift) | (lost != 0);
    uint64_t kept = m >> 39;
    uint64_t rem = m & ((1ULL << 39) - 1ULL);
    uint64_t half = 1ULL << 38;
    uint64_t inc = (rem > half) || (rem == half && (kept & 1ULL));
    return (sign << 31) | (uint32_t)(kept + inc);
  }
  uint64_t kept = m >> 39;
  uint64_t rem = m & ((1ULL << 39) - 1ULL);
  uint64_t half = 1ULL << 38;
  uint64_t inc = (rem > half) || (rem == half && (kept & 1ULL));
  uint64_t frac = (kept - (1ULL << 23)) + inc;
  if (frac == (1ULL << 23)) {
    biased++;
    frac = 0;
  }
  if (biased >= 255)
    return (sign << 31) | 0x7f800000u;
  return (sign << 31) | ((uint32_t)biased << 23) | (uint32_t)frac;
}

static void unpack_f32(uint32_t u, uint32_t *sign, int *exp, uint32_t *sig, int *cls) {
  *sign = u >> 31;
  uint32_t e = (u >> 23) & 0xffu;
  uint32_t f = u & 0x007fffffu;
  if (e == 0xffu) {
    *cls = f ? 3 : 2;
    *exp = 0;
    *sig = f;
  } else if (e == 0) {
    if (!f) {
      *cls = 0;
      *exp = 0;
      *sig = 0;
    } else {
      int ex = -126;
      while (!(f & 0x00800000u)) {
        f <<= 1;
        ex--;
      }
      *cls = 1;
      *exp = ex;
      *sig = f;
    }
  } else {
    *cls = 1;
    *exp = (int)e - 127;
    *sig = f | 0x00800000u;
  }
}

static uint32_t ref_add(uint32_t a, uint32_t b) {
  uint32_t sa, sb, siga, sigb;
  int ea, eb, ca, cb;
  unpack_f32(a, &sa, &ea, &siga, &ca);
  unpack_f32(b, &sb, &eb, &sigb, &cb);
  if (ca == 3)
    return qnan_u32(a);
  if (cb == 3)
    return qnan_u32(b);
  if (ca == 2 && cb == 2)
    return sa == sb ? a : 0xffc00000u;
  if (ca == 2)
    return a;
  if (cb == 2)
    return b;
  if (ca == 0 && cb == 0)
    return (sa & sb) << 31;
  if (ca == 0)
    return b;
  if (cb == 0)
    return a;
  if (ea < eb || (ea == eb && siga < sigb)) {
    uint32_t ts = sa; sa = sb; sb = ts;
    int te = ea; ea = eb; eb = te;
    uint32_t tg = siga; siga = sigb; sigb = tg;
  }
  uint64_t ma = (uint64_t)siga << 39;
  uint64_t mb = (uint64_t)sigb << 39;
  int d = ea - eb;
  if (d > 62) {
    mb = 1;
  } else if (d > 0) {
    uint64_t lost = mb & ((1ULL << d) - 1ULL);
    mb = (mb >> d) | (lost != 0);
  }
  uint64_t m;
  if (sa == sb) {
    m = ma + mb;
    if (m >= (1ULL << 63)) {
      uint64_t lost = m & 1ULL;
      m = (m >> 1) | lost;
      ea++;
    }
  } else {
    m = ma - mb;
    if (m == 0)
      return 0u;
    while (m < (1ULL << 62)) {
      m <<= 1;
      ea--;
    }
  }
  return round_pack_f32(sa, ea, m);
}

/* A NaN keeps its sign: subss does not negate it. */
static uint32_t ref_sub(uint32_t a, uint32_t b) { return ref_add(a, (b & 0x7fffffffu) > 0x7f800000u ? b : b ^ 0x80000000u); }

static uint32_t ref_mul(uint32_t a, uint32_t b) {
  uint32_t sa, sb, siga, sigb;
  int ea, eb, ca, cb;
  unpack_f32(a, &sa, &ea, &siga, &ca);
  unpack_f32(b, &sb, &eb, &sigb, &cb);
  uint32_t sr = sa ^ sb;
  if (ca == 3)
    return qnan_u32(a);
  if (cb == 3)
    return qnan_u32(b);
  if ((ca == 2 && cb == 0) || (ca == 0 && cb == 2))
    return 0xffc00000u;
  if (ca == 2 || cb == 2)
    return (sr << 31) | 0x7f800000u;
  if (ca == 0 || cb == 0)
    return sr << 31;
  uint64_t p = (uint64_t)siga * (uint64_t)sigb;
  int er = ea + eb;
  uint64_t m;
  if (p >= (1ULL << 47)) {
    m = p << 15;
    er++;
  } else {
    m = p << 16;
  }
  return round_pack_f32(sr, er, m);
}

static uint32_t ref_div(uint32_t a, uint32_t b) {
  uint32_t sa, sb, siga, sigb;
  int ea, eb, ca, cb;
  unpack_f32(a, &sa, &ea, &siga, &ca);
  unpack_f32(b, &sb, &eb, &sigb, &cb);
  uint32_t sr = sa ^ sb;
  if (ca == 3)
    return qnan_u32(a);
  if (cb == 3)
    return qnan_u32(b);
  if ((ca == 2 && cb == 2) || (ca == 0 && cb == 0))
    return 0xffc00000u;
  if (ca == 2 || cb == 0)
    return (sr << 31) | 0x7f800000u;
  if (ca == 0 || cb == 2)
    return sr << 31;
  uint64_t num = (uint64_t)siga << 40;
  uint64_t q = num / (uint64_t)sigb;
  uint64_t rem = num % (uint64_t)sigb;
  int er = ea - eb;
  uint64_t m;
  if (q >= (1ULL << 40)) {
    m = (q << 22) | (rem != 0);
  } else {
    m = (q << 23) | (rem != 0);
    er--;
  }
  return round_pack_f32(sr, er, m);
}

static uint32_t ref_sqrt(uint32_t a) {
  uint32_t sa, siga;
  int ea, ca;
  unpack_f32(a, &sa, &ea, &siga, &ca);
  if (ca == 3)
    return qnan_u32(a);
  if (ca == 0)
    return a;
  if (sa)
    return 0xffc00000u;
  if (ca == 2)
    return a;
  uint64_t v = (uint64_t)siga;
  int e = ea;
  if ((e & 1) == 0) {
    v <<= 1;
    e -= 1;
  }
  int e_base = e - 23; /* even */
  uint64_t rem = 0, root = 0;
  for (int i = 0; i < 56; i++) {
    uint64_t pair = (i <= 12) ? ((v >> (2 * (12 - i))) & 3u) : 0u;
    rem = (rem << 2) | pair;
    uint64_t trial = (root << 2) | 1u;
    if (rem >= trial) {
      rem -= trial;
      root = (root << 1) | 1u;
    } else {
      root <<= 1;
    }
  }
  int er = (e_base / 2) - 43;
  int er_msb = er + 54;
  uint64_t m;
  if (root >= (1ULL << 55)) {
    m = (root << 7) | (rem != 0);
    er_msb++;
  } else {
    m = (root << 8) | (rem != 0);
  }
  return round_pack_f32(0, er_msb, m);
}

/* An integer as a float: sign and magnitude. */
static uint32_t ref_from_int(uint32_t sign, uint64_t m) {
  if (!m)
    return 0;
  int msb = 63 - __builtin_clzll(m);
  return round_pack_f32(sign, msb, msb == 63 ? (m >> 1) | (m & 1) : m << (62 - msb));
}

/* ---- Operations under test (compiled with -msse or higher) -------------- */
#if defined(__GNUC__)
#define SW_NOINLINE __attribute__((noinline))
#define SW_INLINE static inline __attribute__((always_inline))
#else
#define SW_NOINLINE
#define SW_INLINE static inline
#endif

SW_INLINE float do_add(float a, float b) { return a + b; }
SW_INLINE float do_sub(float a, float b) { return a - b; }
SW_INLINE float do_mul(float a, float b) { return a * b; }
SW_INLINE float do_div(float a, float b) { return a / b; }
SW_INLINE float do_sqrt(float a) { return __builtin_sqrtf(a); }

SW_NOINLINE uint32_t op_add(uint32_t a, uint32_t b) { return f2u(do_add(u2f(a), u2f(b))); }
SW_NOINLINE uint32_t op_sub(uint32_t a, uint32_t b) { return f2u(do_sub(u2f(a), u2f(b))); }
SW_NOINLINE uint32_t op_mul(uint32_t a, uint32_t b) { return f2u(do_mul(u2f(a), u2f(b))); }
SW_NOINLINE uint32_t op_div(uint32_t a, uint32_t b) { return f2u(do_div(u2f(a), u2f(b))); }
SW_NOINLINE uint32_t op_sqrt(uint32_t a) { return f2u(do_sqrt(u2f(a))); }

/* Each result is used in a subtraction: what was not rounded shows there, also when the last store rounds. */
SW_NOINLINE uint32_t op_i32(int32_t x, uint32_t c) { float f = (float)x; return f2u(f - u2f(c)); }
SW_NOINLINE uint32_t op_u32(uint32_t x, uint32_t c) { float f = (float)x; return f2u(f - u2f(c)); }
SW_NOINLINE uint32_t op_i64(int64_t x, uint32_t c) { float f = (float)x; return f2u(f - u2f(c)); }
SW_NOINLINE uint32_t op_u64(uint64_t x, uint32_t c) { float f = (float)x; return f2u(f - u2f(c)); }
/* One expression: llvm.fmuladd without -ffp-contract=off. */
SW_NOINLINE uint32_t op_muladd(uint32_t a, uint32_t b, uint32_t c) { return f2u(u2f(a) * u2f(b) + u2f(c)); }
/* The optimizer makes a float operation of these. */
SW_NOINLINE uint32_t op_narrow_add(uint32_t a, uint32_t b, uint32_t c) {
  float r = (float)((double)u2f(a) + (double)u2f(b));
  return f2u(r - u2f(c));
}
SW_NOINLINE uint32_t op_narrow_mul(uint32_t a, uint32_t b, uint32_t c) {
  float r = (float)((double)u2f(a) * (double)u2f(b));
  return f2u(r - u2f(c));
}
/* A function from elsewhere that leaves 64 bits of pi in st(0), as x87 libraries may. */
__asm__(".text\n.globl x87_outside\nx87_outside:\n\tfldpi\n\tret\n");
float x87_outside(void);
SW_NOINLINE uint32_t op_outside(uint32_t c) { return f2u(x87_outside() - u2f(c)); }
#if defined(__SSE__)
SW_NOINLINE __attribute__((target("avx512f"))) uint32_t op_reduce_add(const uint32_t *v, uint32_t c) {
  return f2u(_mm512_reduce_add_ps(_mm512_loadu_ps((const float *)v)) - u2f(c));
}
SW_NOINLINE __attribute__((target("avx512f"))) uint32_t op_reduce_mul(const uint32_t *v, uint32_t c) {
  return f2u(_mm512_reduce_mul_ps(_mm512_loadu_ps((const float *)v)) - u2f(c));
}
SW_NOINLINE __attribute__((target("avx512f"))) void op_cvt16(uint32_t *r, const int32_t *v, uint32_t c) {
  _mm512_storeu_ps(r, _mm512_sub_ps(_mm512_cvtepi32_ps(_mm512_loadu_si512(v)), _mm512_set1_ps(u2f(c))));
}
#endif
static uint32_t ref_reduce(const uint32_t *v, uint32_t (*op)(uint32_t, uint32_t)) {
  uint32_t t[16];
  memcpy(t, v, sizeof t);
  for (unsigned n = 8; n; n /= 2)
    for (unsigned i = 0; i < n; i++)
      t[i] = op(t[i], t[n + i]);
  return t[0];
}

/* Mixed expressions that exercise inlining and 80-bit excess precision on x87. */
SW_NOINLINE uint32_t op_mix_am(uint32_t a, uint32_t b, uint32_t c) {
  float x = do_mul(u2f(b), u2f(c));
  return f2u(do_add(u2f(a), x));
}
SW_NOINLINE uint32_t op_mix_chain(uint32_t a, uint32_t b, uint32_t c) {
  float t = do_add(u2f(a), u2f(b));
  float u = do_sub(t, u2f(c));
  float v = do_mul(u, u2f(b));
  return f2u(do_div(v, u2f(a)));
}
SW_NOINLINE uint32_t op_mix_sq(uint32_t a, uint32_t b) {
  float t = do_mul(u2f(b), u2f(b));
  return f2u(do_add(u2f(a), t));
}
SW_NOINLINE uint32_t op_mix_sqrt_add(uint32_t a, uint32_t b) {
  float s = do_sqrt(u2f(a));
  return f2u(do_add(s, u2f(b)));
}
SW_NOINLINE uint32_t op_mix_div_add(uint32_t a, uint32_t b, uint32_t c) {
  float q = do_div(u2f(a), u2f(b));
  return f2u(do_add(q, u2f(c)));
}
SW_NOINLINE uint32_t op_mix_add_add(uint32_t a, uint32_t b, uint32_t c) {
  float s = do_add(u2f(a), u2f(b));
  return f2u(do_add(s, u2f(c)));
}
SW_NOINLINE uint32_t op_mix_sub_sub(uint32_t a, uint32_t b, uint32_t c) {
  float s = do_sub(u2f(a), u2f(b));
  return f2u(do_sub(s, u2f(c)));
}

#if defined(__SSE__)
SW_NOINLINE uint32_t op_vec_addmul(uint32_t a, uint32_t b) {
  float va[4] = {u2f(a), u2f(b), u2f(a), u2f(b)};
  float vb[4] = {u2f(b), u2f(b), u2f(a), u2f(a)};
  float vr[4];
  _mm_storeu_ps(vr, _mm_add_ps(_mm_loadu_ps(va), _mm_mul_ps(_mm_loadu_ps(vb), _mm_loadu_ps(vb))));
  return f2u(vr[0]);
}
#endif

static uint64_t rng_state = 0x9e3779b97f4a7c15ULL;
static uint32_t rng_u32(void) {
  uint64_t x = rng_state;
  x ^= x << 13;
  x ^= x >> 7;
  x ^= x << 17;
  rng_state = x;
  return (uint32_t)(x >> 16);
}

static unsigned mismatches = 0;
static unsigned nan_two_diff = 0;

static void check_eq(const char *name, uint32_t a, uint32_t b, uint32_t got, uint32_t want) {
  if (got == want)
    return;
  if (is_nan_u32(a) && is_nan_u32(b) && is_nan_u32(got) && is_nan_u32(want)) {
    /* Documented remaining difference: x87 picks the larger NaN significand. */
    nan_two_diff++;
    return;
  }
  if (mismatches < 16)
    printf("MISMATCH %s(%08x, %08x): got %08x want %08x\n", name, a, b, got, want);
  mismatches++;
}

/* An expression of three operands: two NaNs among them meet somewhere. */
static void check_eq3(const char *name, uint32_t a, uint32_t b, uint32_t c, uint32_t got, uint32_t want) {
  if (is_nan_u32(a) + is_nan_u32(b) + is_nan_u32(c) >= 2 && is_nan_u32(got) && is_nan_u32(want))
    nan_two_diff += got != want;
  else
    check_eq(name, a, b, got, want);
}

int main(void) {
  /* Dense edge-case set: zeros, denormals, normal borders, powers of two,
   * midpoints/ties, overflow borders, infinities, quiet and signaling NaNs. */
  static const uint32_t base[] = {
    0x00000000u, /* +0 */
    0x00000001u, /* min subnormal */
    0x00000002u,
    0x00000003u,
    0x000000ffu,
    0x003fffffu,
    0x00400000u,
    0x007ffffeu,
    0x007fffffu, /* max subnormal */
    0x00800000u, /* min normal = 2^-126 */
    0x00800001u,
    0x01000000u, /* 2^-125 */
    0x1f800000u, /* 2^-64 */
    0x33000000u, /* 2^-25 */
    0x33800000u, /* 2^-24 (half ulp at 1.0) */
    0x33800001u, /* just above half ulp at 1.0 */
    0x34000000u, /* 2^-23 (ulp at 1.0) */
    0x3f000000u, /* 0.5 */
    0x3f7fffffu, /* 1 - 2^-24 */
    0x3f800000u, /* 1.0 */
    0x3f800001u, /* 1 + 2^-23 */
    0x3f800002u,
    0x3fa00000u, /* 1.25 */
    0x3fc00000u, /* 1.5 */
    0x40000000u, /* 2.0 */
    0x40400000u, /* 3.0 */
    0x4b000000u, /* 2^23 */
    0x4b800000u, /* 2^24 */
    0x5f800000u, /* 2^64 */
    0x7effffffu,
    0x7f000000u, /* 2^127 */
    0x7f7ffffeu,
    0x7f7fffffu, /* FLT_MAX */
    0x7f800000u, /* +inf */
    0x7f800001u, /* SNaN payload 1 */
    0x7fc00000u, /* QNaN payload 0 */
    0x7fc00001u, /* QNaN payload 1 */
    0x7fc00002u, /* QNaN payload 2 */
    0x7fffffffu, /* QNaN all ones */
  };
  const unsigned nb = (unsigned)(sizeof(base) / sizeof(base[0]));
  uint32_t vals[2 * (sizeof(base) / sizeof(base[0]))];
  unsigned nv = 0;
  for (unsigned i = 0; i < nb; i++) {
    vals[nv++] = base[i];
    vals[nv++] = base[i] | 0x80000000u;
  }

  for (unsigned i = 0; i < nv; i++) {
    uint32_t a = vals[i];
    check_eq("sqrt", a, 0u, op_sqrt(a), ref_sqrt(a));
    for (unsigned j = 0; j < nv; j++) {
      uint32_t b = vals[j];
      check_eq("add", a, b, op_add(a, b), ref_add(a, b));
      check_eq("sub", a, b, op_sub(a, b), ref_sub(a, b));
      check_eq("mul", a, b, op_mul(a, b), ref_mul(a, b));
      check_eq("div", a, b, op_div(a, b), ref_div(a, b));
      check_eq("mix_sq", a, b, op_mix_sq(a, b), ref_add(a, ref_mul(b, b)));
#if defined(__SSE__)
      check_eq("vec_addmul", a, b, op_vec_addmul(a, b), ref_add(a, ref_mul(b, b)));
#endif
    }
  }

  /* Targeted x87 excess-precision witnesses (fail immediately without 32-bit rounding):
   *   (1.0 + 2^-24) + 2^-24:
   *     IEEE f32: RN(1 + 2^-24) = 1.0, then 1.0 + 2^-24 = 1.0.
   *     x87 fp80: 1 + 2^-24 kept in 80 bits, then + 2^-24 = 1 + 2^-23 (0x3f800001).
   *   (FLT_MAX + 2^103) - 2^103:
   *     IEEE f32: overflows to +inf, then +inf.
   *     x87 fp80: does not overflow, subtracts back to FLT_MAX.
   */
  struct { uint32_t a, b, c; } witnesses[] = {
    { 0x33800000u, 0x3f800000u, 0x33800000u },
    { 0x3f800000u, 0x3f800001u, 0x33800000u },
    { 0x7f7fffffu, 0x73000000u, 0x73000000u },
    { 0x3f800000u, 0x3f800001u, 0x3f7fffffu },
  };
  for (unsigned k = 0; k < sizeof(witnesses) / sizeof(witnesses[0]); k++) {
    uint32_t a = witnesses[k].a, b = witnesses[k].b, c = witnesses[k].c;
    check_eq("witness_am", a, b, op_mix_am(a, b, c), ref_add(a, ref_mul(b, c)));
    check_eq("witness_chain", a, b, op_mix_chain(a, b, c),
             ref_div(ref_mul(ref_sub(ref_add(a, b), c), b), a));
  }
  /* Dedicated single-operation witnesses (each fails if only that op is unrounded):
   *   add:  (1.0 + 2^-24) + 2^-24     -> IEEE 1.0,            x87 1 + 2^-23
   *   sub:  (1.0 - 2^-25) - 2^-25     -> IEEE 1.0,            x87 1 - 2^-24
   *   mul:  2^-24 + (1+2^-23)^2       -> IEEE 1 + 2^-22,      x87 1 + 2^-22 + 2^-23
   *   div:  (1.0 / 3.0) + (-2^-26)    -> IEEE 0x3eaaaaab,     x87 0x3eaaaaaa
   *   sqrt: sqrt(2.0) + 2^-25         -> IEEE 0x3fb504f3,     x87 0x3fb504f4
   */
  /* Through a volatile: a function that is called once with constants is computed by the compiler. */
  volatile uint32_t one = 0x3f800000u, two = 0x40000000u, three = 0x40400000u, e24 = 0x33800000u, e25 = 0x33000000u, me26 = 0xb2800000u;
  check_eq("witness_fadd", 0x3f800000u, 0x33800000u,
           op_mix_add_add(one, e24, e24),
           ref_add(ref_add(0x3f800000u, 0x33800000u), 0x33800000u));
  check_eq("witness_fsub", 0x3f800000u, 0x33000000u,
           op_mix_sub_sub(one, e25, e25),
           ref_sub(ref_sub(0x3f800000u, 0x33000000u), 0x33000000u));
  check_eq("witness_fmul", 0x33800000u, 0x3f800001u,
           op_mix_sq(0x33800000u, 0x3f800001u),
           ref_add(0x33800000u, ref_mul(0x3f800001u, 0x3f800001u)));
  check_eq("witness_fdiv", 0x3f800000u, 0x40400000u,
           op_mix_div_add(one, three, me26),
           ref_add(ref_div(0x3f800000u, 0x40400000u), 0xb2800000u));
  check_eq("witness_sqrt", 0x40000000u, 0x33000000u,
           op_mix_sqrt_add(two, e25),
           ref_add(ref_sqrt(0x40000000u), 0x33000000u));

  check_eq("outside", 0, 0, op_outside(0x40490fdbu), 0u);
  for (unsigned n = 0; n < 20000; n++) {
    uint64_t r = ((uint64_t)rng_u32() << 32 | rng_u32()) >> (rng_u32() % 64u);
    uint32_t w = (uint32_t)r;
    /* The number itself, rounded: the difference is zero, or what the rounding took away. */
    uint32_t f = ref_from_int((uint32_t)((int32_t)w < 0), (int32_t)w < 0 ? 0u - (uint64_t)(int64_t)(int32_t)w : w);
    check_eq("i32", w, f, op_i32((int32_t)w, f), 0u);
#if defined(__SSE__)
    int32_t q[16];
    uint32_t got[16];
    for (int i = 0; i < 16; i++)
      q[i] = (int32_t)w;
    op_cvt16(got, q, f);
    for (int i = 0; i < 16; i++)
      check_eq("cvt16", w, f, got[i], 0u);
#endif
    f = ref_from_int(0, w);
    check_eq("u32", w, f, op_u32(w, f), 0u);
    f = ref_from_int((int64_t)r < 0, (int64_t)r < 0 ? 0u - r : r);
    check_eq("i64", (uint32_t)(r >> 32), w, op_i64((int64_t)r, f), 0u);
    f = ref_from_int(0, r);
    check_eq("u64", (uint32_t)(r >> 32), w, op_u64(r, f), 0u);

    uint32_t v[16];
    for (int i = 0; i < 16; i++)
      v[i] = (rng_u32() & 0x807fffffu) | ((120u + (rng_u32() % 14u)) << 23);
    f = ref_reduce(v, ref_mul);
    check_eq("muladd", v[0], v[1], op_muladd(v[0], v[1], ref_mul(v[0], v[1]) ^ 0x80000000u), 0u);
    f = ref_div(v[0], v[1]);
    check_eq("div_sub", v[0], v[1], op_mix_div_add(v[0], v[1], f ^ 0x80000000u), 0u);
    f = ref_sqrt(v[2] & 0x7fffffffu);
    check_eq("sqrt_sub", v[2], 0u, op_mix_sqrt_add(v[2] & 0x7fffffffu, f ^ 0x80000000u), 0u);
    f = ref_reduce(v, ref_mul);
    check_eq("muladd2", v[0], v[1], op_muladd(v[0], v[1], v[2]), ref_add(ref_mul(v[0], v[1]), v[2]));
    check_eq("narrow_add", v[0], v[1], op_narrow_add(v[0], v[1], v[2]), ref_sub(ref_add(v[0], v[1]), v[2]));
    check_eq("narrow_mul", v[0], v[1], op_narrow_mul(v[0], v[1], v[2]), ref_sub(ref_mul(v[0], v[1]), v[2]));
#if defined(__SSE__)
    check_eq("reduce_mul", v[0], v[1], op_reduce_mul(v, f), 0u);
    f = ref_reduce(v, ref_add);
    check_eq("reduce_add", v[0], v[1], op_reduce_add(v, f), 0u);
#endif
  }

  /* Random sweep, including tightly clustered exponents like wzory/main.c. */
  for (unsigned n = 0; n < 50000; n++) {
    uint32_t a = rng_u32();
    uint32_t b = rng_u32();
    uint32_t c = rng_u32();
    check_eq("rand_add", a, b, op_add(a, b), ref_add(a, b));
    check_eq("rand_sub", a, b, op_sub(a, b), ref_sub(a, b));
    check_eq("rand_mul", a, b, op_mul(a, b), ref_mul(a, b));
    check_eq("rand_div", a, b, op_div(a, b), ref_div(a, b));
    check_eq("rand_sqrt", a, 0u, op_sqrt(a), ref_sqrt(a));
    check_eq3("rand_mix_am", a, b, c, op_mix_am(a, b, c), ref_add(a, ref_mul(b, c)));
    check_eq3("rand_mix_chain", a, b, c, op_mix_chain(a, b, c),
             ref_div(ref_mul(ref_sub(ref_add(a, b), c), b), a));

    uint32_t a2 = (rng_u32() & 0x807fffffu) | ((120u + (rng_u32() % 16u)) << 23);
    uint32_t b2 = (rng_u32() & 0x807fffffu) | ((120u + (rng_u32() % 16u)) << 23);
    uint32_t c2 = (rng_u32() & 0x807fffffu) | ((112u + (rng_u32() % 32u)) << 23);
    check_eq("cluster_am", a2, b2, op_mix_am(a2, b2, c2), ref_add(a2, ref_mul(b2, c2)));
    check_eq("cluster_sq", a2, b2, op_mix_sq(a2, b2), ref_add(a2, ref_mul(b2, b2)));
  }

  /* Verify 2-argument NaN count is reported cleanly for visibility. */
  printf("x87_equiv: mismatches=%u two_nan_diff=%u\n", mismatches, nan_two_diff);
  return mismatches ? 1 : 0;
}
