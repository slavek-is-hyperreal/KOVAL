// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// TDPBF16PS and TDPFP16PS in software against Intel SDE: every K and N, numbers that allow mulps + addps and
// numbers that do not (the exponent sums at both bounds), denormals, signed zeros, cancellation, Inf and NaN, a
// second operand kept and reused, the __tile_* family, and a caller with another MXCSR.
//
// Which NaN comes out rests on SDE alone, and SDE answers differently on different hosts. So in the output every
// NaN is one and the same NaN; built with -DNANBITS the program prints hashes of the raw bits instead, which the
// test compares only where SDE agrees with the scalar model (amx_hw.c).
#include "amx_ops.h"

#ifdef AMX_RT
void swarog_amx_test_tdpbf16ps(unsigned, unsigned, unsigned);
void swarog_amx_test_tdpfp16ps(unsigned, unsigned, unsigned);
#define dpf(fp16, d, a, b) ((fp16) ? swarog_amx_test_tdpfp16ps(d, a, b) : swarog_amx_test_tdpbf16ps(d, a, b))
#else
static void dpf(int fp16, unsigned d, unsigned a, unsigned b) {
  (void)a, (void)b;
  if (d == 0 && !fp16) _tile_dpbf16ps(0, 1, 2);
  else if (d == 0) _tile_dpfp16ps(0, 1, 2);
  else if (!fp16) _tile_dpbf16ps(5, 6, 7);
  else _tile_dpfp16ps(5, 6, 7);
}
#endif

static uint16_t A[512] __attribute__((aligned(64))), B[512] __attribute__((aligned(64)));
static uint32_t Cin[256] __attribute__((aligned(64))), out[256] __attribute__((aligned(64)));
static unsigned char cfg[64];
// AMX_NOFP16=1: for a real processor without AMX-FP16
#ifdef AMX_RT
#define FP16 1
#else
int fflush(FILE *);
char *getenv(const char *);
#define FP16 (!getenv("AMX_NOFP16"))
#endif
static int pick(int lo, int hi) { return lo + (int)(rnd() % (unsigned)(hi - lo + 1)); }

#define KINDS 8
// one element; kind: 0 ordinary, 1 products near the lower bound, 2 near the upper bound, 3 any bits,
// 4 zeros and denormals mixed in, 5 few values that cancel, 6 ordinary with NaN and Inf, 7 sums that become tiny
static uint16_t element(int fp16, int kind, int base) {
  uint64_t r = rnd();
  uint16_t sign = r & 0x8000, frac = (r >> 16) & (fp16 ? 1023 : 127);
  int top = fp16 ? 31 : 255, mid = fp16 ? 15 : 127, shift = fp16 ? 10 : 7, e;
  switch (kind) {
  case 1: e = fp16 ? (int)(r >> 32) % 3 : base + (int)((r >> 32) & 1) * (int)((r >> 40) & 7) / 5; break;
  case 2: e = fp16 ? 28 + (int)((r >> 32) % 3) : base + (int)((r >> 32) % 3); break;
  case 3: return (uint16_t)(r >> 24);
  case 4: e = (r >> 32) & 3 ? ((r >> 34) & 1 ? 0 : mid - 2) : 0; frac = (r >> 36) & 1 ? frac : 0; break;
  case 5: return (uint16_t)(sign | (mid << shift) | ((r >> 16) & 1));
  case 7: e = fp16 ? (int)((r >> 32) % 2) : base + (int)((r >> 32) & 1); frac = (r >> 16) & 1; break;
  default: e = mid + (int)((r >> 32) % 9) - 4; break;
  }
  if (kind == 6 && !((r >> 48) % 24))
    return (uint16_t)(sign | (top << shift) | (((r >> 56) & 1) ? frac : 0));
  if (e < 0) e = 0;
  if (e > top - 1) e = top - 1;
  return (uint16_t)(sign | (e << shift) | frac);
}
// A negative denormal destination of TDPFP16PS or a complex product: the manual gives the last addition DAZ, but
// SDE 10.17 on an Intel host without FMA keeps the denormal there and flushes it to -0 (for TDPBF16PS it treats it
// as zero). So the comparison with SDE does not use them for these; amx_hw.c does for FP16, on a real processor.
static void no_negative_denormals(void) {
  for (int i = 0; i < 256; i++)
    if (!(Cin[i] & 0x7f800000u) && (Cin[i] & 0x007fffffu))
      Cin[i] &= 0x7fffffffu;
}
static void fill(int fp16, int kind) {
  // BF16 bounds: the biased exponents sum to 128 below and to 380 above
  int sum = kind == 2 ? pick(377, 383) : kind == 7 ? pick(128, 140) : pick(116, 134);
  int ea = kind == 2 ? sum / 2 : sum / 2, eb = sum - ea;
  for (int i = 0; i < 512; i++) {
    A[i] = element(fp16, kind, ea - (kind == 2));
    B[i] = element(fp16, kind, eb - (kind == 2));
  }
  for (int i = 0; i < 256; i++) {
    uint64_t r = rnd();
    uint32_t v = (uint32_t)(r >> 32);
    switch (r % 8) {
    case 0: v = 0; break;
    case 1: v = 0x80000000u; break;
    case 2: v &= 0x807fffffu; break;                                 // denormal
    case 3: v = (v & 0x807fffffu) | 0x3f800000u; break;
    case 4: v = (v & 0x80ffffffu); break;                            // tiny
    case 5: v = (kind == 3 || kind == 6) ? v | 0x7f800000u : v; break; // NaN, Inf
    default: break;
    }
    Cin[i] = v;
  }
  if (fp16)
    no_negative_denormals();
}

static uint64_t hash(uint64_t h, const void *p, unsigned n) {
  const unsigned char *b = p;
  for (unsigned i = 0; i < n; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
static uint64_t result(uint64_t h) {
#ifndef NANBITS
  for (int i = 0; i < 256; i++)
    if ((out[i] & 0x7fffffffu) > 0x7f800000u)
      out[i] = 0x7fc00000u;
#endif
  return hash(h, out, sizeof out);
}

// tiles d, d+1, d+2 as c, a, b of the shape m x n, k
static void setup(int d, int m, int k, int n) {
  int rows[8], colsb[8];
  for (int t = 0; t < 8; t++) rows[t] = 16, colsb[t] = 64;
  rows[d] = rows[d + 1] = m;
  rows[d + 2] = k;
  colsb[d] = colsb[d + 2] = 4 * n;
  colsb[d + 1] = 4 * k;
  config(cfg, rows, colsb, 0);
  ldcfg(cfg);
}

static uint64_t test_dp(int fp16) {
  uint64_t h = 0;
  for (int k = 1; k <= 16; k++)
    for (int n = 1; n <= 16; n++)
      for (int kind = 0; kind < KINDS; kind++) {
        int m = (kind & 1) ? 16 : pick(1, 16), d = (int)(rnd() & 1) * 5;
        fill(fp16, kind);
        setup(d, m, k, n);
        load(d, Cin, 64);
        load(d + 1, A, 64);
        load(d + 2, B, 64);
        dpf(fp16, d, d + 1, d + 2);
        dpf(fp16, d, d + 1, d + 2); // on its own result
        memset(out, 0, sizeof out);
        store(d, out, 64);
        h = result(h);
      }
  release();
  return h;
}

// one second operand through INT8, BF16 and FP16 products: its split form must follow
static uint64_t test_mix(void) {
  uint64_t h = 0;
  for (int i = 0; i < 300; i++) {
    int m = pick(1, 16);
    fill((int)(rnd() & 1) & FP16, 0);
    no_negative_denormals();
    setup(0, m, m, m);
    load(1, A, 64);
    load(2, B, 64);
    for (int step = 0; step < 8; step++) {
      int what = (int)(rnd() % 3);
      load(0, Cin, 64);
      if (what == 2)
        dp((int)(rnd() % 4), 0);
      else
        dpf(what & FP16, 0, 1, 2);
      if (!(rnd() % 4)) {
        fill((int)(rnd() & 1) & FP16, 0);
        no_negative_denormals();
        load(2, B, 64);
      }
      memset(out, 0, sizeof out);
      store(0, out, 64);
      h = result(h);
    }
  }
  release();
  return h;
}

// the caller's MXCSR (rounding toward zero, denormals kept, flags set) neither changes the result nor is changed
static uint64_t test_mxcsr(void) {
  uint64_t h = 0;
  static const unsigned csr[4] = {0x7f80, 0x5f80 | 0x21, 0x1f80 | 0x8040, 0x3f80 | 0x3f};
  unsigned old = _mm_getcsr();
  for (int i = 0; i < 400; i++) {
    int fp16 = i & 1 & FP16, kind = (i / 2) % KINDS, k = pick(1, 16), n = pick(1, 16);
    fill(fp16, kind);
    setup(0, 16, k, n);
    load(0, Cin, 64);
    load(1, A, 64);
    load(2, B, 64);
    _mm_setcsr(csr[i % 4]);
    dpf(fp16, 0, 1, 2);
    unsigned after = _mm_getcsr();
    _mm_setcsr(old);
    store(0, out, 64);
    h = result(h);
    h = fnv_u64(h, after);
  }
  release();
  return h;
}

#ifndef AMX_RT
#define NI __attribute__((noinline))
NI static void value_dp(int fp16, int m, int k, int n) {
  __tile1024i a = {(unsigned short)m, (unsigned short)(4 * k)}, b = {(unsigned short)k, (unsigned short)(4 * n)},
              c = {(unsigned short)m, (unsigned short)(4 * n)};
  __tile_loadd(&a, A, 64);
  __tile_loadd(&b, B, 64);
  __tile_loadd(&c, Cin, 64);
  if (fp16)
    __tile_dpfp16ps(&c, a, b);
  else
    __tile_dpbf16ps(&c, a, b);
  __tile_stored(out, 64, c);
}
static uint64_t test_values(int fp16) {
  uint64_t h = 0;
  for (int i = 0; i < 600; i++) {
    int m = pick(1, 16), k = pick(1, 16), n = pick(1, 16);
    fill(fp16, i % KINDS);
    memset(out, 0, sizeof out);
    value_dp(fp16, m, k, n);
    h = result(h);
  }
  release();
  return h;
}
#endif

static void line(const char *name, uint64_t h) { printf("%s %08x%08x\n", name, (unsigned)(h >> 32), (unsigned)h); }

int main(void) {
  amx_permission();
  line("tdpbf16ps", test_dp(0));
  if (FP16)
    line("tdpfp16ps", test_dp(1));
  line("mix", test_mix());
  line("mxcsr", test_mxcsr());
#ifndef AMX_RT
  line("values-bf16", test_values(0));
  if (FP16)
    line("values-fp16", test_values(1));
#endif
  return 0;
}
