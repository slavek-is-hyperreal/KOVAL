// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// BF16 values around the intrinsics: __m128bh, __m256bh, __m512bh and __bf16 passed to and
// returned from functions that are not inlined, kept in structures, arrays and globals,
// blended, shuffled and picked in loops, and the casts (__bf16)float and (float)__bf16. On a
// target without bf16 hardware SWARog writes these values as half (lower/bf16.inc); every bit
// of them must survive, NaNs and denormals included. The native instructions on an SDE chip
// are the oracle (test/groups/bf16.sh).
#include "bf16_common.h"

struct Pack { __m128bh v; __bf16 s; __m256bh w; };
static __bf16 table[8] = {1.0f, -2.5f, 0.0f, -0.0f, 3.0f, 0.5f, 100.0f, -1.0f};
static __m128bh last;

NI static __bf16 s_pass(__bf16 a, int k, __bf16 b) { return k ? a : b; }
NI static __m128bh v128_pass(__m128bh a, int k, __m128bh b) { return k ? a : b; }
NI static __m256bh v256_pass(int k, __m256bh a, __m256bh b) { return k ? a : b; }
NI static __m512bh v512_pass(__m512bh a, __m512bh b, int k) { return k ? a : b; }
NI static void pack(struct Pack *p, __m128bh v, __bf16 s, __m256bh w) { p->v = v; p->s = s; p->w = w; last = v; }
NI static struct Pack repack(struct Pack p) { struct Pack q = {p.v, p.s, p.w}; return q; }
NI static __m128bh blend(__m128bh a, __m128bh b, unsigned char k) { return _mm_mask_cvtne2ps_pbh(a, k, _mm_loadu_ps((const float *)&b), _mm_setzero_ps()); }
NI static float widen(__bf16 a) { return (float)a; }
NI static double widen2(__bf16 a) { return (double)a; }
NI static __bf16 narrow(float a) { return (__bf16)a; }
NI static __bf16 neg(__bf16 a) { return -a; }
NI static __bf16 pick(__m128bh v, int i) { return v[i & 7]; }
NI static __m128bh put_in(__m128bh v, __bf16 x, int i) { v[i & 7] = x; return v; }
NI static __m128bh shuffle(__m128bh a, __m128bh b) { return __builtin_shufflevector(a, b, 7, 8, 0, 15, 3, 9, 1, 12); }
NI static __m128bh loop(const __bf16 *p, int n, int k) {
  __m128bh acc = (__m128bh)_mm_setzero_si128();
  for (int i = 0; i < n; i++) {
    __m128bh x = (__m128bh)_mm_loadu_si128((const __m128i *)(p + 8 * i));
    if ((k >> i) & 1) acc = x;
  }
  return acc;
}

static uint16_t stable(uint16_t v) {
  if (!(v & 0x7f80)) return v & 0x8000;
  if ((v & 0x7fff) > 0x7f80) return v | 0x40;
  return v;
}

int main(void) {
  uint64_t hs = H0, hv = H0, hp = H0, hc = H0, hl = H0;
  for (int i = 0; i < 4 * ITERS; i++) {
    V512 x = gen16(), y = gen16(), f = gen32();
    int k = (int)(rnd() & 0xffff);
    __bf16 a, b;
    // Scalar __bf16 values are normal, zero, infinite or quiet: the native build of LLVM 18
    // converts a scalar bfloat argument to float and back (vcvtneps2bf16), which flushes
    // denormals and quiets NaNs. Vectors, natively and lowered, keep every bit.
    memcpy(&a, &(uint16_t){stable(x.w[0])}, 2); memcpy(&b, &(uint16_t){stable(y.w[1])}, 2);
    __m128bh va = (__m128bh)_mm_loadu_si128((const __m128i *)x.b), vb = (__m128bh)_mm_loadu_si128((const __m128i *)y.b);
    __m256bh wa = (__m256bh)_mm256_loadu_si256((const __m256i *)x.b), wb = (__m256bh)_mm256_loadu_si256((const __m256i *)y.b);
    __m512bh za = (__m512bh)_mm512_loadu_si512((const void *)x.b), zb = (__m512bh)_mm512_loadu_si512((const void *)y.b);
    float fl;
    // The oracle converts with vcvtneps2bf16 here, too, and loses a denormal (llvm-project#221052); the lowered code
    // keeps it on purpose. So none goes in: bf16_denormal.c checks them against computed values.
    uint32_t fb = f.d[0] & 0x7f800000 ? f.d[0] : f.d[0] & 0x80000000;
    memcpy(&fl, &fb, 4);
    unsigned m = MODES[i % NMODES];
    HASH(hs, s_pass(a, k & 1, b));
    HASH(hv, v128_pass(va, k & 2, vb));
    HASH(hv, v256_pass(k & 4, wa, wb));
    HASH(hv, v512_pass(za, zb, k & 8));
    struct Pack p;
    pack(&p, va, a, wb);
    p = repack(p);
    HASH(hp, p.v); HASH(hp, p.s); HASH(hp, p.w); HASH(hp, last);
    HASH(hp, table[k & 7]);
    HASH(hp, pick(va, k)); HASH(hp, put_in(vb, a, k)); HASH(hp, shuffle(va, vb)); HASH(hp, neg(a));
    HASH(hv, blend(va, vb, (unsigned char)k));
    UNDER(m & ~0x40u, hc, widen(a));
    UNDER((m & ~0x40u) | 0x1F80u, hc, widen2(b)); // cvtss2sd of a signalling NaN raises invalid, natively too
    UNDER(m, hc, narrow(fl));
    HASH(hl, loop((const __bf16 *)x.b, 4, k));
  }
  put("bf16_scalar", hs); put("bf16_vector", hv); put("bf16_memory", hp); put("bf16_casts", hc); put("bf16_loop", hl);
  return 0;
}
