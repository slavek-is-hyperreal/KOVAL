// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The FP8 products (TDPBF8PS, TDPBHF8PS, TDPHBF8PS, TDPHF8PS) against Intel SDE -dmr (clang 23): every K and N;
// random bytes, finite ones, values whose exact sum needs more bits than a double has, signed zeros, Inf and NaN,
// denormal destinations; the __tile_* family; another MXCSR. Every NaN counts as the same NaN (SDE's NaN bits
// depend on its host for the other floating-point products).
#include "amx_ops.h"

#ifdef AMX_RT
void swarog_amx_test_tdpbf8ps(unsigned, unsigned, unsigned);
void swarog_amx_test_tdpbhf8ps(unsigned, unsigned, unsigned);
void swarog_amx_test_tdphbf8ps(unsigned, unsigned, unsigned);
void swarog_amx_test_tdphf8ps(unsigned, unsigned, unsigned);
static void dp8(int form) {
  (form == 0 ? swarog_amx_test_tdpbf8ps : form == 1 ? swarog_amx_test_tdpbhf8ps
   : form == 2 ? swarog_amx_test_tdphbf8ps : swarog_amx_test_tdphf8ps)(0, 1, 2);
}
#else
static void dp8(int form) {
  if (form == 0) _tile_dpbf8ps(0, 1, 2);
  else if (form == 1) _tile_dpbhf8ps(0, 1, 2);
  else if (form == 2) _tile_dphbf8ps(0, 1, 2);
  else _tile_dphf8ps(0, 1, 2);
}
#endif

static unsigned char A[1024] __attribute__((aligned(64))), B[1024] __attribute__((aligned(64))), cfg[64];
static uint32_t Cin[256] __attribute__((aligned(64))), out[256] __attribute__((aligned(64)));
static int pick(int lo, int hi) { return lo + (int)(rnd() % (unsigned)(hi - lo + 1)); }

#define KINDS 6
// kind: 0 any byte, 1 finite, 2 few values (2^12, 1, the smallest; exact sums with ties), 3 zeros of both signs,
// 4 small exponents, 5 finite with one or two infinities of BF8 per element
//
// SDE 10.17 does not keep a NaN that two opposite infinities made: with +Inf, -Inf and a further -Inf among the
// products it returns -Inf (IEEE arithmetic, and the software, give NaN). So an element never meets more than two
// infinite products here, and never together with a NaN.
static unsigned char element(int kind) {
  static const unsigned char few[8] = {0x6c, 0x3c, 0x01, 0x81, 0xec, 0x68, 0x00, 0x80};
  uint64_t r = rnd();
  unsigned char x = (unsigned char)(r >> 24);
  switch (kind) {
  case 0: return (x & 0x7f) == 0x7c ? x ^ 4 : x;
  case 2: return few[r % 8];
  case 3: return (r & 7) || (x & 0x7f) == 0x7c ? x & 0x80 : x;
  case 4: return x & 0x8f;
  default: return (x & 0x7c) == 0x7c ? x & 0xbf : (x & 0x7f) == 0x7f ? x ^ 1 : x;
  }
}
static void fill(int kind) {
  for (int i = 0; i < 1024; i++)
    A[i] = element(kind), B[i] = element(kind);
  if (kind == 5) // in every row: one dword of the first operand with one or two infinities
    for (int m = 0; m < 16; m++) {
      A[64 * m] = (rnd() & 1) ? 0x7c : 0xfc;
      if (rnd() & 1)
        A[64 * m + 1] = (rnd() & 1) ? 0x7c : 0xfc;
    }
  for (int i = 0; i < 256; i++) {
    uint64_t r = rnd();
    uint32_t v = (uint32_t)(r >> 32);
    switch (r % 8) {
    case 0: v = 0; break;
    case 1: v = 0x80000000u; break;
    case 2: v &= 0x807fffffu; break;                        // denormal
    case 3: v = (v & 0x807fffffu) | 0x4b000000u; break;     // where one unit is the last bit
    case 4: v = (v & 0x80ffffffu); break;                   // tiny
    case 5: v = kind == 0 || kind == 5 ? v | 0x7f800000u : v; break; // NaN, Inf
    default: v = (v & 0x807fffffu) | (uint32_t)(100 + (r >> 8) % 60) << 23; break;
    }
    Cin[i] = v;
  }
}
static uint64_t result(uint64_t h) {
#ifndef NANBITS
  for (int i = 0; i < 256; i++)
    if ((out[i] & 0x7fffffffu) > 0x7f800000u)
      out[i] = 0x7fc00000u;
#endif
  const unsigned char *b = (const unsigned char *)out;
  for (unsigned i = 0; i < sizeof out; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
static void setup(int m, int k, int n) {
  int rows[8] = {m, m, k, 0, 0, 0, 0, 0}, colsb[8] = {4 * n, 4 * k, 4 * n, 0, 0, 0, 0, 0};
  config(cfg, rows, colsb, 0);
  ldcfg(cfg);
}
static void line(const char *name, uint64_t h) { printf("%s %08x%08x\n", name, (unsigned)(h >> 32), (unsigned)h); }

static uint64_t test_form(int form) {
  uint64_t h = 0;
  for (int k = 1; k <= 16; k++)
    for (int n = 1; n <= 16; n++)
      for (int kind = 0; kind < KINDS; kind++) {
        int m = (kind & 1) ? 16 : pick(1, 16);
        fill(kind);
        setup(m, k, n);
        load(0, Cin, 64);
        load(1, A, 64);
        load(2, B, 64);
        dp8(form);
        dp8(form); // on its own result
        memset(out, 0, sizeof out);
        store(0, out, 64);
        h = result(h);
      }
  release();
  return h;
}

#ifndef AMX_RT
// the caller's MXCSR neither changes the result nor is changed
static uint64_t test_mxcsr(void) {
  uint64_t h = 0;
  static const unsigned csr[4] = {0x7f80, 0x5fa1, 0x9fc0, 0x3fbf};
  unsigned old = _mm_getcsr();
  for (int i = 0; i < 200; i++) {
    fill(i % KINDS);
    setup(16, pick(1, 16), 16);
    load(0, Cin, 64);
    load(1, A, 64);
    load(2, B, 64);
    _mm_setcsr(csr[i % 4]);
    dp8(i % 4);
    unsigned after = _mm_getcsr();
    _mm_setcsr(old);
    store(0, out, 64);
    h = fnv_u64(result(h), after);
  }
  release();
  return h;
}
__attribute__((noinline)) static void value_dp(int form, int m, int k, int n) {
  __tile1024i a = {(unsigned short)m, (unsigned short)(4 * k)}, b = {(unsigned short)k, (unsigned short)(4 * n)},
              c = {(unsigned short)m, (unsigned short)(4 * n)};
  __tile_loadd(&a, A, 64);
  __tile_loadd(&b, B, 64);
  __tile_loadd(&c, Cin, 64);
  if (form == 0) __tile_dpbf8ps(&c, a, b);
  else if (form == 1) __tile_dpbhf8ps(&c, a, b);
  else if (form == 2) __tile_dphbf8ps(&c, a, b);
  else __tile_dphf8ps(&c, a, b);
  __tile_stored(out, 64, c);
}
static uint64_t test_values(void) {
  uint64_t h = 0;
  for (int i = 0; i < 800; i++) {
    fill(i % KINDS);
    memset(out, 0, sizeof out);
    value_dp(i % 4, pick(1, 16), pick(1, 16), pick(1, 16));
    h = result(h);
  }
  release();
  return h;
}
#endif

int main(void) {
  amx_permission();
  line("tdpbf8ps", test_form(0));
  line("tdpbhf8ps", test_form(1));
  line("tdphbf8ps", test_form(2));
  line("tdphf8ps", test_form(3));
#ifndef AMX_RT
  line("mxcsr", test_mxcsr());
  line("values", test_values());
#endif
  return 0;
}
