// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Equivalence test of the SSE3, SSSE3 (MMX registers) and AVX lowerings (rules/sse3avx.automagicon).
// Prints "<name> <fnv1a hash of all results>"; the oracle is the same program without the pass.
// All data is made of integers, so no x87 or SSE arithmetic of the test touches a NaN.
#include "equiv_common.h"

#ifdef SWAROG_NOLIBC
typedef unsigned long usize;
#else
typedef size_t usize;
#endif
int mprotect(void *, usize, int);
#ifdef SWAROG_NOLIBC
int fflush(void *);
#endif

#define NOINL __attribute__((noinline))

// ---- operands ----------------------------------------------------------------------------
static const uint32_t F32_EDGE[] = {
    0x00000000, 0x80000000, 0x3f800000, 0xbf800000, 0x3fc00000, 0xc0200000, 0x3f000000, 0xbf000000,
    0x7f800000, 0xff800000, 0x7f7fffff, 0xff7fffff, 0x00800000, 0x80800000, 0x00000001, 0x80000001,
    0x007fffff, 0x807fffff, 0x4effffff, 0x4f000000, 0xcf000000, 0xcf000001, 0x33800000, 0x4b000001,
    0x7fc00000, 0xffc00000, 0x7fc00001, 0x7fc12345, 0xffd54321, 0x7f800001, 0xff812345, 0x7fbfffff};
static const uint64_t F64_EDGE[] = {
    0x0000000000000000ull, 0x8000000000000000ull, 0x3ff0000000000000ull, 0xbff8000000000000ull,
    0x4004000000000000ull, 0xc004000000000000ull, 0x3fe0000000000000ull, 0x7ff0000000000000ull,
    0xfff0000000000000ull, 0x7fefffffffffffffull, 0x0010000000000000ull, 0x0000000000000001ull,
    0x800fffffffffffffull, 0x41dfffffffc00000ull, 0x41dfffffffe00000ull, 0x41e0000000000000ull,
    0xc1e0000000000000ull, 0xc1e0000000100000ull, 0xc1e0000000200000ull, 0x47efffffe0000000ull,
    0x47effffff0000000ull, 0x380fffffffffffffull, 0x3810000000000000ull, 0x36a0000000000001ull,
    0x3ff0000010000000ull, 0x3ff0000030000000ull, 0x7ff8000000000000ull, 0xfff8000000000000ull,
    0x7ff8000000012345ull, 0xfffc000012345678ull, 0x7ff0000000000001ull, 0xfff4567800000000ull};

static uint32_t f32op(void) {
  uint64_t r = rnd();
  switch (r & 3) {
  case 0: return F32_EDGE[(r >> 8) % 32];
  case 1: return (uint32_t)(r >> 8);
  case 2: return (((uint32_t)(r >> 8)) & 0x807fffff) | ((uint32_t)(100 + ((r >> 40) % 60)) << 23);
  default: return 0x7f800000u | (uint32_t)(r >> 8 & 0x807fffff) | 1; // NaN with a payload of its own
  }
}
static uint64_t f64op(void) {
  uint64_t r = rnd(), s = rnd();
  switch (r & 3) {
  case 0: return F64_EDGE[(r >> 8) % 32];
  case 1: return s;
  case 2: return (s & 0x800fffffffffffffull) | ((uint64_t)(1023 - 40 + ((r >> 40) % 80)) << 52);
  default: return 0x7ff0000000000001ull | (s & 0x800fffffffffffffull);
  }
}

typedef union {
  uint8_t b[32];
  uint16_t w[16];
  uint32_t d[8];
  uint64_t q[4];
} Block;
static void fill(Block *o, int kind) { // 0 bytes, 1 f32, 2 f64
  for (int i = 0; i < 8; i++)
    o->d[i] = (uint32_t)rnd();
  if (kind == 1)
    for (int i = 0; i < 8; i++)
      o->d[i] = f32op();
  if (kind == 2)
    for (int i = 0; i < 4; i++)
      o->q[i] = f64op();
}

static uint64_t fnv_mem(uint64_t h, const void *p, int n) {
  for (int i = 0; i < n; i++)
    h = fnv_byte(h, ((const uint8_t *)p)[i]);
  return h;
}
#define INIT 0xcbf29ce484222325ull
static void report(const char *name, uint64_t h) { printf("%s %08x%08x\n", name, (uint32_t)(h >> 32), (uint32_t)h);
  fflush(0); // a mutated lowering may fault later: the lines so far must survive
}

static const uint32_t MODES[] = {0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9fc0, 0x9f80, 0x1fc0};
#define NMODES 7

#define LD(p) _mm_loadu_ps((const float *)(p))
#define LDD(p) _mm_loadu_pd((const double *)(p))
#define LDI(p) _mm_loadu_si128((const __m128i *)(p))
#define LD8(p) _mm256_loadu_ps((const float *)(p))
#define LD8D(p) _mm256_loadu_pd((const double *)(p))
#define LD8I(p) _mm256_loadu_si256((const __m256i *)(p))
#define ST(p, v) _mm_storeu_ps((float *)(p), v)
#define STD(p, v) _mm_storeu_pd((double *)(p), v)
#define STI(p, v) _mm_storeu_si128((__m128i *)(p), v)
#define ST8(p, v) _mm256_storeu_ps((float *)(p), v)
#define ST8D(p, v) _mm256_storeu_pd((double *)(p), v)
#define ST8I(p, v) _mm256_storeu_si256((__m256i *)(p), v)

// ---- floating point: horizontal, addsub, blendv, conversions ------------------------------
#define BIN(name, load, store, fn)                                                                  \
  NOINL static void name(const Block *a, const Block *b, Block *o) { store(o, fn(load(a), load(b))); }
BIN(hadd_ps, LD, ST, _mm_hadd_ps)
BIN(hsub_ps, LD, ST, _mm_hsub_ps)
BIN(addsub_ps, LD, ST, _mm_addsub_ps)
BIN(hadd_pd, LDD, STD, _mm_hadd_pd)
BIN(hsub_pd, LDD, STD, _mm_hsub_pd)
BIN(addsub_pd, LDD, STD, _mm_addsub_pd)
BIN(hadd_ps256, LD8, ST8, _mm256_hadd_ps)
BIN(hsub_ps256, LD8, ST8, _mm256_hsub_ps)
BIN(addsub_ps256, LD8, ST8, _mm256_addsub_ps)
BIN(hadd_pd256, LD8D, ST8D, _mm256_hadd_pd)
BIN(hsub_pd256, LD8D, ST8D, _mm256_hsub_pd)
BIN(addsub_pd256, LD8D, ST8D, _mm256_addsub_pd)
// with an operand in memory: the backend likes to swap the operands of an addition to fold it
NOINL static void hadd_mem(const Block *a, const Block *b, Block *o) {
  ST(o, _mm_hadd_ps(LD(a), _mm_load_ps((const float *)b)));
}
NOINL static void addsub_mem(const Block *a, const Block *b, Block *o) {
  ST(o, _mm_addsub_ps(_mm_load_ps((const float *)a), LD(b)));
}

typedef void (*binfn)(const Block *, const Block *, Block *);
static void run_bin(const char *name, binfn f, int kind, int bytes) {
  uint64_t h = INIT;
  rng_state = 0x1234567;
  for (int m = 0; m < NMODES; m++) {
    _mm_setcsr(MODES[m]);
    for (int i = 0; i < 1500; i++) {
      static Block a __attribute__((aligned(32))), b __attribute__((aligned(32))), o;
      fill(&a, kind);
      fill(&b, kind);
      f(&a, &b, &o);
      h = fnv_mem(h, &o, bytes);
    }
  }
  _mm_setcsr(0x1f80);
  report(name, h);
}

// ---- dp_ps 256, every immediate -----------------------------------------------------------
// Two lines: dp_ps256 with every NaN result replaced by one pattern, dp_ps256_nan with the exact
// bits. Which NaN dpps returns differs between processors; with -DDP_NO_PAYLOAD (a host with
// another order, dpps-nan-order.sh) the second line is not compared.
#define DP(i)                                                                                       \
  NOINL static void dp##i(const Block *a, const Block *b, Block *o) { ST8(o, _mm256_dp_ps(LD8(a), LD8(b), 0x##i)); }
#define R16(M, p) M(p##0) M(p##1) M(p##2) M(p##3) M(p##4) M(p##5) M(p##6) M(p##7)                   \
  M(p##8) M(p##9) M(p##a) M(p##b) M(p##c) M(p##d) M(p##e) M(p##f)
#define R256(M) R16(M, 0) R16(M, 1) R16(M, 2) R16(M, 3) R16(M, 4) R16(M, 5) R16(M, 6) R16(M, 7)     \
  R16(M, 8) R16(M, 9) R16(M, a) R16(M, b) R16(M, c) R16(M, d) R16(M, e) R16(M, f)
R256(DP)
#define DPN(i) dp##i,
static const binfn DPF[256] = {R256(DPN)};
static void run_dp(void) {
  uint64_t h = INIT, exact = INIT;
  rng_state = 0xd9;
  for (int m = 0; m < NMODES; m++) {
    _mm_setcsr(MODES[m]);
    for (int imm = 0; imm < 256; imm++)
      for (int i = 0; i < 24; i++) {
        Block a, b, o;
        fill(&a, 1);
        fill(&b, 1);
        // a few cases with every element a NaN of its own, and with finite values only
        if (i < 4)
          for (int k = 0; k < 8; k++) {
            if (i & 1) a.d[k] = 0x7fc00100u + k;
            if (i & 2) b.d[k] = 0xffc00200u + k;
          }
        DPF[imm](&a, &b, &o);
        exact = fnv_mem(exact, &o, 32);
        for (int k = 0; k < 8; k++)
          if ((o.d[k] & 0x7fffffffu) > 0x7f800000u)
            o.d[k] = 0x7fc00000u;
        h = fnv_mem(h, &o, 32);
      }
  }
  _mm_setcsr(0x1f80);
  report("dp_ps256", h);
#ifdef DP_NO_PAYLOAD
  exact = 0;
#endif
  report("dp_ps256_nan", exact);
}

// ---- conversions, movemask, blendv --------------------------------------------------------
NOINL static void cvtpd2ps(const Block *a, const Block *b, Block *o) { (void)b; ST(o, _mm256_cvtpd_ps(LD8D(a))); }
NOINL static void cvtpd2dq(const Block *a, const Block *b, Block *o) { (void)b; STI(o, _mm256_cvtpd_epi32(LD8D(a))); }
NOINL static void cvttpd2dq(const Block *a, const Block *b, Block *o) { (void)b; STI(o, _mm256_cvttpd_epi32(LD8D(a))); }
NOINL static void cvttps2dq(const Block *a, const Block *b, Block *o) { (void)b; ST8I(o, _mm256_cvttps_epi32(LD8(a))); }
NOINL static void movmsk_ps(const Block *a, const Block *b, Block *o) { (void)b; o->d[0] = _mm256_movemask_ps(LD8(a)); }
NOINL static void movmsk_pd(const Block *a, const Block *b, Block *o) { (void)b; o->d[0] = _mm256_movemask_pd(LD8D(a)); }
NOINL static void blendv_ps(const Block *a, const Block *b, const Block *c, Block *o) {
  ST8(o, _mm256_blendv_ps(LD8(a), LD8(b), LD8(c)));
}
NOINL static void blendv_pd(const Block *a, const Block *b, const Block *c, Block *o) {
  ST8D(o, _mm256_blendv_pd(LD8D(a), LD8D(b), LD8D(c)));
}
static void run_blendv(void) {
  uint64_t h = INIT;
  rng_state = 0xb1;
  for (int i = 0; i < 4000; i++) {
    Block a, b, c, o;
    fill(&a, 0); fill(&b, 0); fill(&c, i % 3);
    blendv_ps(&a, &b, &c, &o);
    h = fnv_mem(h, &o, 32);
    blendv_pd(&a, &b, &c, &o);
    h = fnv_mem(h, &o, 32);
  }
  report("blendv256", h);
}

// ---- rcp, rsqrt: the bits are those of the CPU's own 128-bit instruction -------------------
NOINL static void rcp256(const Block *a, Block *o, int sq) {
  ST8(o, sq ? _mm256_rsqrt_ps(LD8(a)) : _mm256_rcp_ps(LD8(a)));
}
NOINL static void rcp128(const Block *a, Block *o, int sq) {
  ST(o->d, sq ? _mm_rsqrt_ps(LD(a->d)) : _mm_rcp_ps(LD(a->d)));
  ST(o->d + 4, sq ? _mm_rsqrt_ps(LD(a->d + 4)) : _mm_rcp_ps(LD(a->d + 4)));
}
static void run_rcp(void) {
  for (int sq = 0; sq < 2; sq++) {
    uint32_t differ = 0, inaccurate = 0;
    rng_state = 0x7c9;
    for (int m = 0; m < NMODES; m++) {
      _mm_setcsr(MODES[m]);
      for (int i = 0; i < 20000; i++) {
        Block a, o, r;
        fill(&a, i & 1);
        if (i < 32)
          for (int k = 0; k < 8; k++)
            a.d[k] = F32_EDGE[(i + k) % 32];
        rcp256(&a, &o, sq);
        rcp128(&a, &r, sq);
        for (int k = 0; k < 8; k++)
          differ += o.d[k] != r.d[k];
        // relative error at most 1.5 * 2^-12 for normal positive inputs with a normal result
        for (int k = 0; k < 8; k++) {
          uint32_t x = a.d[k];
          if (m == 0 && x >= 0x01000000u && x < 0x7e000000u) {
            float fx, fy;
            memcpy(&fx, &x, 4);
            memcpy(&fy, &o.d[k], 4);
            double p = sq ? (double)fx * fy * fy : (double)fx * fy;
            double lim = (sq ? 3.0 : 1.5) / 4096 + 1e-6;
            inaccurate += !(p > 1 - lim && p < 1 + lim);
          }
        }
      }
    }
    _mm_setcsr(0x1f80);
    report(sq ? "rsqrt256" : "rcp256", ((uint64_t)differ << 32) | inaccurate);
  }
}

// ---- test instructions ---------------------------------------------------------------------
#define TESTS(name, T, load, fz, fc, fn)                                                            \
  NOINL static int name##_z(const Block *a, const Block *b) { return fz(load(a), load(b)); }        \
  NOINL static int name##_c(const Block *a, const Block *b) { return fc(load(a), load(b)); }        \
  NOINL static int name##_n(const Block *a, const Block *b) { return fn(load(a), load(b)); }
TESTS(tps, __m128, LD, _mm_testz_ps, _mm_testc_ps, _mm_testnzc_ps)
TESTS(tpd, __m128d, LDD, _mm_testz_pd, _mm_testc_pd, _mm_testnzc_pd)
TESTS(tps8, __m256, LD8, _mm256_testz_ps, _mm256_testc_ps, _mm256_testnzc_ps)
TESTS(tpd8, __m256d, LD8D, _mm256_testz_pd, _mm256_testc_pd, _mm256_testnzc_pd)
TESTS(tsi, __m256i, LD8I, _mm256_testz_si256, _mm256_testc_si256, _mm256_testnzc_si256)
typedef int (*testfn)(const Block *, const Block *);
static void run_tests(const char *name, testfn z, testfn c, testfn n) {
  uint64_t h = INIT;
  rng_state = 0x7e57;
  for (int i = 0; i < 30000; i++) {
    Block a, b;
    // sparse bits, so that each flag takes both values; sometimes one half decides alone
    for (int k = 0; k < 4; k++) {
      uint64_t r = rnd(), s = rnd();
      a.q[k] = i & 1 ? r : r & s & rnd();
      b.q[k] = i & 2 ? rnd() : rnd() & rnd() & rnd();
    }
    switch ((i >> 2) % 6) {
    case 1: for (int k = 0; k < 4; k++) b.q[k] &= a.q[k]; break;   // CF
    case 2: for (int k = 0; k < 4; k++) b.q[k] &= ~a.q[k]; break;  // ZF
    case 3: b.q[0] &= a.q[0]; b.q[1] &= a.q[1]; b.q[2] &= ~a.q[2]; b.q[3] &= ~a.q[3]; break;
    case 4: b.q[0] &= ~a.q[0]; b.q[1] &= ~a.q[1]; b.q[2] &= a.q[2]; b.q[3] &= a.q[3]; break;
    case 5: for (int k = 0; k < 4; k++) b.q[k] = k == (int)(a.q[0] >> 7 & 3) ? 1ull << (31 + 32 * (i & 1)) : 0; break;
    }
    int r = z(&a, &b) | c(&a, &b) << 1 | n(&a, &b) << 2;
    h = fnv_byte(h, (uint8_t)r);
  }
  report(name, h);
}

// ---- permutevar -----------------------------------------------------------------------------
NOINL static void perm_ps(const Block *a, const Block *c, Block *o) { ST(o, _mm_permutevar_ps(LD(a), LDI(c))); }
NOINL static void perm_pd(const Block *a, const Block *c, Block *o) { STD(o, _mm_permutevar_pd(LDD(a), LDI(c))); }
NOINL static void perm_ps8(const Block *a, const Block *c, Block *o) { ST8(o, _mm256_permutevar_ps(LD8(a), LD8I(c))); }
NOINL static void perm_pd8(const Block *a, const Block *c, Block *o) { ST8D(o, _mm256_permutevar_pd(LD8D(a), LD8I(c))); }
NOINL static void perm_const(const Block *a, const Block *c, Block *o) {
  (void)c;
  ST8(o, _mm256_permutevar_ps(LD8(a), _mm256_setr_epi32(3, 1, -2, 7, 0, 0, 5, 2)));
}

// ---- lddqu, zeroupper -------------------------------------------------------------------------
NOINL static void lddqu128(const uint8_t *p, Block *o) { STI(o, _mm_lddqu_si128((const __m128i *)p)); }
NOINL static void lddqu256(const uint8_t *p, Block *o) { ST8I(o, _mm256_lddqu_si256((const __m256i *)p)); }
NOINL static void zeroed(const Block *a, const Block *b, Block *o) {
  __m256 x = LD8(a), y = LD8(b);
  _mm256_zeroupper();
  __m256 z = _mm256_hadd_ps(x, y);
  _mm256_zeroall();
  ST8(o, _mm256_addsub_ps(z, x));
}
static void run_mem(void) {
  static uint8_t buf[96];
  uint64_t h = INIT, h2 = INIT;
  rng_state = 0x1dd;
  for (int i = 0; i < 96; i++)
    buf[i] = (uint8_t)rnd();
  for (int off = 0; off < 64; off++) {
    Block o;
    lddqu128(buf + off, &o);
    h = fnv_mem(h, &o, 16);
    lddqu256(buf + off, &o);
    h2 = fnv_mem(h2, &o, 32);
  }
  report("lddqu128", h);
  report("lddqu256", h2);
}

// ---- masked load and store at page boundaries -------------------------------------------------
// The middle page is accessible, its neighbours are not: an element whose mask is off must not be
// touched. ML(name, element, width, loadcall, storecall)
static uint8_t pages[4 * 4096] __attribute__((aligned(4096)));
#define MID (pages + 4096)
NOINL static void ml4(const float *p, const Block *m, Block *o) { ST(o, _mm_maskload_ps(p, LDI(m))); }
NOINL static void ml8(const float *p, const Block *m, Block *o) { ST8(o, _mm256_maskload_ps(p, LD8I(m))); }
NOINL static void ml2d(const double *p, const Block *m, Block *o) { STD(o, _mm_maskload_pd(p, LDI(m))); }
NOINL static void ml4d(const double *p, const Block *m, Block *o) { ST8D(o, _mm256_maskload_pd(p, LD8I(m))); }
NOINL static void ms4(float *p, const Block *m, const Block *v) { _mm_maskstore_ps(p, LDI(m), LD(v)); }
NOINL static void ms8(float *p, const Block *m, const Block *v) { _mm256_maskstore_ps(p, LD8I(m), LD8(v)); }
NOINL static void ms2d(double *p, const Block *m, const Block *v) { _mm_maskstore_pd(p, LDI(m), LDD(v)); }
NOINL static void ms4d(double *p, const Block *m, const Block *v) { _mm256_maskstore_pd(p, LD8I(m), LD8D(v)); }

static void mask_case(int which, void *p, const Block *m, const Block *v, Block *o, int store) {
  if (!store) {
    switch (which) {
    case 0: ml4((const float *)p, m, o); break;
    case 1: ml8((const float *)p, m, o); break;
    case 2: ml2d((const double *)p, m, o); break;
    default: ml4d((const double *)p, m, o); break;
    }
  } else {
    switch (which) {
    case 0: ms4((float *)p, m, v); break;
    case 1: ms8((float *)p, m, v); break;
    case 2: ms2d((double *)p, m, v); break;
    default: ms4d((double *)p, m, v); break;
    }
  }
}
static void set_mask(Block *m, int which, unsigned bits) {
  for (int i = 0; i < 8; i++)
    m->d[i] = (uint32_t)rnd() & 0x7fffffff; // only the sign bit counts
  int esz = which < 2 ? 1 : 2;
  for (int i = 0; i < 8 / esz; i++)
    if (bits >> i & 1)
      m->d[i * esz + esz - 1] |= 0x80000000u;
}
static void run_mask(void) {
  static const char *const NAMES[4] = {"maskmov_ps", "maskmov_ps256", "maskmov_pd", "maskmov_pd256"};
  static const int N[4] = {4, 8, 2, 4}, W[4] = {4, 4, 8, 8};
  for (int i = 0; i < 3 * 4096; i++)
    MID[i - 4096] = (uint8_t)(i * 7 + 3);
  if (mprotect(pages, 4096, 0) || mprotect(MID + 4096, 4096, 0)) {
    printf("mprotect failed\n");
    return;
  }
  for (int which = 0; which < 4; which++) {
    uint64_t h = INIT;
    rng_state = 0x3a5 + which;
    int n = N[which], w = W[which];
    for (unsigned bits = 0; bits < 1u << n; bits++) {
      // k elements of the vector lie before the boundary
      for (int k = 0; k <= n; k++)
        for (int side = 0; side < 2; side++) {
          unsigned allowed = side == 0 ? (1u << k) - 1 : ((1u << n) - 1) & ~((1u << k) - 1);
          // side 0: the accessible page ends inside the vector; side 1: it starts inside it
          unsigned use = bits & allowed;
          uint8_t *p = side == 0 ? MID + 4096 - k * w : MID - k * w;
          Block m, v, o;
          set_mask(&m, which, use);
          fill(&v, 0);
          memset(&o, 0x55, sizeof o);
          mask_case(which, p, &m, &v, &o, 0);
          h = fnv_mem(h, &o, n * w);
          mask_case(which, p, &m, &v, &o, 1);
          h = fnv_mem(h, MID, 64);
          h = fnv_mem(h, MID + 4096 - 64, 64);
        }
      // canaries inside the page
      Block m, v, o;
      set_mask(&m, which, bits);
      fill(&v, 0);
      mask_case(which, MID + 1024 + 1, &m, &v, &o, 1);
      h = fnv_mem(h, MID + 1024, 48);
    }
    // nothing selected: not even the address is used
    Block m, v, o;
    set_mask(&m, which, 0);
    fill(&v, 0);
    memset(&o, 0x55, sizeof o);
    mask_case(which, pages + 100, &m, &v, &o, 0);
    h = fnv_mem(h, &o, n * w);
    mask_case(which, pages + 100, &m, &v, &o, 1);
    mprotect(MID, 4096, 1); // read only: a store with an empty mask writes nothing
    mask_case(which, MID + 8, &m, &v, &o, 1);
    mprotect(MID, 4096, 3);
    report(NAMES[which], h);
  }
  mprotect(pages, 4096, 3);
  mprotect(MID + 4096, 4096, 3);
}

// ---- SSSE3 on the MMX registers ---------------------------------------------------------------
static __m64 LDM(const void *p) { __m64 v; memcpy(&v, p, 8); return v; }
static void STM(void *p, __m64 v) { memcpy(p, &v, 8); }
#define M1(name, fn) NOINL static void name(const Block *a, const Block *b, Block *o) { (void)b; STM(o, fn(LDM(a))); _mm_empty(); }
#define M2(name, fn) NOINL static void name(const Block *a, const Block *b, Block *o) { STM(o, fn(LDM(a), LDM(b))); _mm_empty(); }
M1(abs8, _mm_abs_pi8)
M1(abs16, _mm_abs_pi16)
M1(abs32, _mm_abs_pi32)
M2(haddw, _mm_hadd_pi16)
M2(haddd, _mm_hadd_pi32)
M2(haddsw, _mm_hadds_pi16)
M2(hsubw, _mm_hsub_pi16)
M2(hsubd, _mm_hsub_pi32)
M2(hsubsw, _mm_hsubs_pi16)
M2(maddubs, _mm_maddubs_pi16)
M2(mulhrs, _mm_mulhrs_pi16)
M2(shufb, _mm_shuffle_pi8)
M2(signb, _mm_sign_pi8)
M2(signw, _mm_sign_pi16)
M2(signd, _mm_sign_pi32)
#define AL(n) M2X(alignr##n, n)
#define M2X(name, n) NOINL static void name(const Block *a, const Block *b, Block *o) { STM(o, _mm_alignr_pi8(LDM(a), LDM(b), n)); _mm_empty(); }
#define ALIGNS(M) M(0) M(1) M(2) M(3) M(4) M(5) M(6) M(7) M(8) M(9) M(10) M(11) M(12) M(13) M(14) M(15) \
  M(16) M(17) M(18) M(23) M(24) M(31) M(32) M(127) M(128) M(255)
ALIGNS(AL)
#define ALN(n) alignr##n,
static const binfn ALF[] = {ALIGNS(ALN)};

static void mmx_fill(Block *x) {
  static const uint16_t E[] = {0, 1, 0x7f, 0x80, 0xff, 0x100, 0x7fff, 0x8000, 0x8001, 0xffff, 0x7f80, 0x807f};
  for (int i = 0; i < 4; i++) {
    uint64_t r = rnd();
    x->w[i] = r & 1 ? E[(r >> 8) % 12] : (uint16_t)(r >> 16);
  }
}
static void run_mmx(const char *name, binfn f) {
  uint64_t h = INIT;
  rng_state = 0x3317;
  for (int i = 0; i < 20000; i++) {
    Block a, b, o;
    mmx_fill(&a);
    mmx_fill(&b);
    f(&a, &b, &o);
    h = fnv_mem(h, &o, 8);
  }
  report(name, h);
}
// x87 arithmetic after _mm_empty: the lowered code must leave the registers as usable. Two
// functions, because the compiler does not know that MMX and x87 share registers.
NOINL static void x87_mmx(const Block *a, Block *o) {
  STM(o, _mm_shuffle_pi8(_mm_hadd_pi16(LDM(a), LDM(a)), LDM(a)));
  _mm_empty();
}
NOINL static void x87(const Block *a, Block *o) {
  long double x = (long double)(int)a->d[0], y = (long double)((a->d[1] >> 3) + 1);
  long double q = x / y + x * y;
  double d = (double)q;
  memcpy(&o->q[1], &d, 8);
}
static void run_x87(void) {
  uint64_t h = INIT;
  rng_state = 0x87;
  for (int i = 0; i < 2000; i++) {
    Block a, o;
    mmx_fill(&a);
    x87_mmx(&a, &o);
    x87(&a, &o);
    h = fnv_mem(h, &o, 16);
  }
  report("x87_after_mmx", h);
}

int main(void) {
  run_bin("hadd_ps", hadd_ps, 1, 16);
  run_bin("hsub_ps", hsub_ps, 1, 16);
  run_bin("addsub_ps", addsub_ps, 1, 16);
  run_bin("hadd_pd", hadd_pd, 2, 16);
  run_bin("hsub_pd", hsub_pd, 2, 16);
  run_bin("addsub_pd", addsub_pd, 2, 16);
  run_bin("hadd_ps256", hadd_ps256, 1, 32);
  run_bin("hsub_ps256", hsub_ps256, 1, 32);
  run_bin("addsub_ps256", addsub_ps256, 1, 32);
  run_bin("hadd_pd256", hadd_pd256, 2, 32);
  run_bin("hsub_pd256", hsub_pd256, 2, 32);
  run_bin("addsub_pd256", addsub_pd256, 2, 32);
  run_bin("hadd_ps_mem", hadd_mem, 1, 16);
  run_bin("addsub_ps_mem", addsub_mem, 1, 16);
  run_dp();
  run_bin("cvtpd2ps256", cvtpd2ps, 2, 16);
  run_bin("cvtpd2dq256", cvtpd2dq, 2, 16);
  run_bin("cvttpd2dq256", cvttpd2dq, 2, 16);
  run_bin("cvttps2dq256", cvttps2dq, 1, 32);
  run_bin("movmsk_ps256", movmsk_ps, 1, 4);
  run_bin("movmsk_pd256", movmsk_pd, 2, 4);
  run_blendv();
  run_rcp();
  run_tests("vtest_ps", tps_z, tps_c, tps_n);
  run_tests("vtest_pd", tpd_z, tpd_c, tpd_n);
  run_tests("vtest_ps256", tps8_z, tps8_c, tps8_n);
  run_tests("vtest_pd256", tpd8_z, tpd8_c, tpd8_n);
  run_tests("ptest_si256", tsi_z, tsi_c, tsi_n);
  run_bin("permilvar_ps", perm_ps, 0, 16);
  run_bin("permilvar_pd", perm_pd, 0, 16);
  run_bin("permilvar_ps256", perm_ps8, 0, 32);
  run_bin("permilvar_pd256", perm_pd8, 0, 32);
  run_bin("permilvar_const", perm_const, 0, 32);
  run_mem();
  run_bin("zeroupper_zeroall", zeroed, 1, 32);
  run_mask();
  run_mmx("abs_pi8", abs8);
  run_mmx("abs_pi16", abs16);
  run_mmx("abs_pi32", abs32);
  run_mmx("hadd_pi16", haddw);
  run_mmx("hadd_pi32", haddd);
  run_mmx("hadds_pi16", haddsw);
  run_mmx("hsub_pi16", hsubw);
  run_mmx("hsub_pi32", hsubd);
  run_mmx("hsubs_pi16", hsubsw);
  run_mmx("maddubs_pi16", maddubs);
  run_mmx("mulhrs_pi16", mulhrs);
  run_mmx("shuffle_pi8", shufb);
  run_mmx("sign_pi8", signb);
  run_mmx("sign_pi16", signw);
  run_mmx("sign_pi32", signd);
  {
    uint64_t h = INIT;
    rng_state = 0xa11;
    for (int k = 0; k < (int)(sizeof ALF / sizeof *ALF); k++)
      for (int i = 0; i < 300; i++) {
        Block a, b, o;
        mmx_fill(&a);
        mmx_fill(&b);
        ALF[k](&a, &b, &o);
        h = fnv_mem(h, &o, 8);
      }
    report("alignr_pi8", h);
  }
  run_x87();
  return 0;
}
