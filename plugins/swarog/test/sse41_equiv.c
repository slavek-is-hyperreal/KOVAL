// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 2: every smmintrin.h (SSE4.1) intrinsic. Those that clang keeps
// as llvm.x86.sse41.* calls are lowered by the pass; the rest (blends, min/max,
// conversions, extract/insert, pmulld, pcmpeqq, pcmpgtq, ...) are generic IR
// and must simply compile for a target without SSE4.1. Build with -msse4.2.
// The native instruction (SDE -nhm) is the oracle.
//
// Floating point: operands are finite unless a test says otherwise. NaN
// payloads of arithmetic results (dpps/dppd) are canonicalized before hashing:
// the payload an x86 add propagates depends on operand order and is not part
// of the exactness claim.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 20000
#endif

enum { K_INT, K_F32, K_F64 };

static const uint32_t f32_edge[] = {
    0x00000000, 0x80000000, 0x3F800000, 0xBF800000, 0x3F000000, 0xBF000000, 0x3FC00000,
    0x40200000, 0xC0200000, 0x40600000, 0x4B000000, 0x4B000001, 0x4AFFFFFF, 0xCB000000,
    0x4B800000, 0x7F7FFFFF, 0xFF7FFFFF, 0x00800000, 0x007FFFFF, 0x00000001, 0x80000001,
    0x3F7FFFFF, 0xBF7FFFFF, 0x3EFFFFFF, 0x41200000, 0x7F800000, 0xFF800000, 0x7FC00000,
    0x7FA00000, 0xFFC00000, 0xFFA00000};
static const uint64_t f64_edge[] = {
    0x0000000000000000ull, 0x8000000000000000ull, 0x3FF0000000000000ull, 0xBFF0000000000000ull,
    0x3FE0000000000000ull, 0xBFE0000000000000ull, 0x3FF8000000000000ull, 0x4004000000000000ull,
    0xC004000000000000ull, 0x4330000000000000ull, 0x4330000000000001ull, 0x432FFFFFFFFFFFFFull,
    0x7FEFFFFFFFFFFFFFull, 0x0010000000000000ull, 0x000FFFFFFFFFFFFFull, 0x0000000000000001ull,
    0x3FEFFFFFFFFFFFFFull, 0x7FF0000000000000ull, 0xFFF0000000000000ull, 0x7FF8000000000000ull,
    0x7FF4000000000000ull, 0xFFF8000000000000ull};

static uint32_t gen_f32(int finite) {
  uint64_t r = rnd();
  uint32_t v;
  switch (r & 7) {
  case 0: case 1: v = f32_edge[(r >> 8) % (sizeof f32_edge / 4)]; break;
  case 2: { float f = (float)((int)((r >> 8) % 81) - 40) * 0.5f; memcpy(&v, &f, 4); break; } // ties
  case 3: { float f = (float)((int)((r >> 8) % 4001) - 2000) / 16.0f; memcpy(&v, &f, 4); break; }
  default: v = (uint32_t)(r >> 16); break;
  }
  if (finite && (v & 0x7F800000u) == 0x7F800000u)
    v &= ~0x40000000u;
  return v;
}
static uint64_t gen_f64(int finite) {
  uint64_t r = rnd(), v;
  switch (r & 7) {
  case 0: case 1: v = f64_edge[(r >> 8) % (sizeof f64_edge / 8)]; break;
  case 2: { double f = (double)((int)((r >> 8) % 81) - 40) * 0.5; memcpy(&v, &f, 8); break; }
  case 3: { double f = (double)((int)((r >> 8) % 4001) - 2000) / 16.0; memcpy(&v, &f, 8); break; }
  default: v = rnd(); break;
  }
  if (finite && (v & 0x7FF0000000000000ull) == 0x7FF0000000000000ull)
    v &= ~0x4000000000000000ull;
  return v;
}
static const uint64_t edge64[] = {0x0ull, ~0ull, 0x0101010101010101ull, 0x7F7F7F7F7F7F7F7Full,
                                  0x8080808080808080ull, 0x8000000080000000ull, 0x7FFFFFFF7FFFFFFFull,
                                  0x8000800080008000ull, 0x7FFF7FFF7FFF7FFFull, 0x00000000FFFFFFFFull,
                                  0xFFFFFFFF00000000ull, 0x8000000000000000ull, 0x7FFFFFFFFFFFFFFFull,
                                  0x00FF00FF00FF00FFull, 0xFF00FF00FF00FF00ull};
static uint64_t gen_i64(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0: case 1: return edge64[(r >> 8) % (sizeof edge64 / 8)];
  case 2: return rnd() & 0x0F0F0F0F0F0F0F0Full;
  case 3: return rnd() & 0x0003000300030003ull;
  default: return rnd();
  }
}
static void gen_vec(uint64_t v[2], int kind, int finite) {
  if (kind == K_F32) {
    uint32_t *f = (uint32_t *)v;
    for (int i = 0; i < 4; i++) f[i] = gen_f32(finite);
  } else if (kind == K_F64) {
    v[0] = gen_f64(finite);
    v[1] = gen_f64(finite);
  } else {
    v[0] = gen_i64();
    v[1] = gen_i64();
  }
}

#define MIXI(v) (*h = fnv_m128(*h, (v)))
#define MIXPS(v) MIXI(_mm_castps_si128(v))
#define MIXPD(v) MIXI(_mm_castpd_si128(v))
#define MIXS(v) (*h = fnv_u64(*h, (uint64_t)(int64_t)(v)))
static __m128i canon_ps(__m128 v) {
  uint32_t f[4];
  _mm_storeu_ps((float *)f, v);
  for (int i = 0; i < 4; i++) if ((f[i] & 0x7FFFFFFFu) > 0x7F800000u) f[i] = 0x7FC00000u;
  return _mm_loadu_si128((__m128i *)f);
}
static __m128i canon_pd(__m128d v) {
  uint64_t f[2];
  _mm_storeu_pd((double *)f, v);
  for (int i = 0; i < 2; i++) if ((f[i] & 0x7FFFFFFFFFFFFFFFull) > 0x7FF0000000000000ull) f[i] = 0x7FF8000000000000ull;
  return _mm_loadu_si128((__m128i *)f);
}
#define MIXPSC(v) MIXI(canon_ps(v))
#define MIXPDC(v) MIXI(canon_pd(v))

#define A_ a
#define B_ b
#define C_ c
#define FA _mm_castsi128_ps(a)
#define FB _mm_castsi128_ps(b)
#define FC _mm_castsi128_ps(c)
#define DA _mm_castsi128_pd(a)
#define DB _mm_castsi128_pd(b)
#define DC _mm_castsi128_pd(c)

// repetition helpers for all-immediate tests
#define R4(M, b) M((b) + 0) M((b) + 1) M((b) + 2) M((b) + 3)
#define R16(M, b) R4(M, (b) + 0) R4(M, (b) + 4) R4(M, (b) + 8) R4(M, (b) + 12)
#define R256(M) R16(M,0) R16(M,16) R16(M,32) R16(M,48) R16(M,64) R16(M,80) R16(M,96) R16(M,112) \
                R16(M,128) R16(M,144) R16(M,160) R16(M,176) R16(M,192) R16(M,208) R16(M,224) R16(M,240)

#define TST(N, ...) static void t_##N(__m128i a, __m128i b, __m128i c, uint64_t *h) { (void)a; (void)b; (void)c; __VA_ARGS__; }

#ifdef __x86_64__
#define _mm_extract_epi64_(v) _mm_extract_epi64((v), 0) ^ _mm_extract_epi64((v), 1)
#define _mm_insert_epi64_(v, w) _mm_insert_epi64((v), _mm_cvtsi128_si64(w), 1)
#else
// i386 has no pextrq/pinsrq: the same values through the 32-bit forms
#define EX64(v, i) ((uint64_t)(uint32_t)_mm_extract_epi32((v), 2 * (i)) | ((uint64_t)(uint32_t)_mm_extract_epi32((v), 2 * (i) + 1) << 32))
#define _mm_extract_epi64_(v) ((int64_t)(EX64((v), 0) ^ EX64((v), 1)))
#define _mm_insert_epi64_(v, w) _mm_insert_epi32(_mm_insert_epi32((v), _mm_extract_epi32((w), 0), 2), _mm_extract_epi32((w), 1), 3)
#endif

// ---- integer (K_INT) ----
TST(blend_epi16, MIXI(_mm_blend_epi16(a, b, 0x5A)); MIXI(_mm_blend_epi16(a, b, 0x00)); MIXI(_mm_blend_epi16(a, b, 0xFF)); MIXI(_mm_blend_epi16(a, b, 0xA5)))
TST(blendv_epi8, MIXI(_mm_blendv_epi8(a, b, c)))
TST(cmpeq_epi64, MIXI(_mm_cmpeq_epi64(a, b)))
TST(cmpgt_epi64, MIXI(_mm_cmpgt_epi64(a, b)); MIXI(_mm_cmpgt_epi64(b, a)))
TST(cvtepi8, MIXI(_mm_cvtepi8_epi16(a)); MIXI(_mm_cvtepi8_epi32(a)); MIXI(_mm_cvtepi8_epi64(a)))
TST(cvtepu8, MIXI(_mm_cvtepu8_epi16(a)); MIXI(_mm_cvtepu8_epi32(a)); MIXI(_mm_cvtepu8_epi64(a)))
TST(cvtepi16, MIXI(_mm_cvtepi16_epi32(a)); MIXI(_mm_cvtepi16_epi64(a)); MIXI(_mm_cvtepi32_epi64(a)))
TST(cvtepu16, MIXI(_mm_cvtepu16_epi32(a)); MIXI(_mm_cvtepu16_epi64(a)); MIXI(_mm_cvtepu32_epi64(a)))
TST(extract_i, MIXS(_mm_extract_epi8(a, 0)); MIXS(_mm_extract_epi8(a, 7)); MIXS(_mm_extract_epi8(a, 15));
    MIXS(_mm_extract_epi32(a, 0)); MIXS(_mm_extract_epi32(a, 3));
    MIXS(_mm_extract_epi64_(a)))
TST(insert_i, MIXI(_mm_insert_epi8(a, (int)_mm_cvtsi128_si32(b), 0)); MIXI(_mm_insert_epi8(a, (int)_mm_cvtsi128_si32(b), 15));
    MIXI(_mm_insert_epi32(a, (int)_mm_cvtsi128_si32(b), 0)); MIXI(_mm_insert_epi32(a, (int)_mm_cvtsi128_si32(b), 3));
    MIXI(_mm_insert_epi64_(a, b)))
TST(minmax_s, MIXI(_mm_max_epi8(a, b)); MIXI(_mm_min_epi8(a, b)); MIXI(_mm_max_epi32(a, b)); MIXI(_mm_min_epi32(a, b)))
TST(minmax_u, MIXI(_mm_max_epu16(a, b)); MIXI(_mm_min_epu16(a, b)); MIXI(_mm_max_epu32(a, b)); MIXI(_mm_min_epu32(a, b)))
TST(phminposuw, MIXI(_mm_minpos_epu16(a)))
#define MPS(I) MIXI(_mm_mpsadbw_epu8(a, b, (I)));
TST(mpsadbw, R256(MPS))
TST(mul32, MIXI(_mm_mul_epi32(a, b)); MIXI(_mm_mullo_epi32(a, b)))
TST(packus_epi32, MIXI(_mm_packus_epi32(a, b)))
TST(ptest, MIXS(_mm_testz_si128(a, b)); MIXS(_mm_testc_si128(a, b)); MIXS(_mm_testnzc_si128(a, b));
    MIXS(_mm_test_all_ones(a)); MIXS(_mm_test_all_zeros(a, b)); MIXS(_mm_test_mix_ones_zeros(a, b)))
static uint8_t sbuf[64] __attribute__((aligned(16)));
TST(stream_load, _mm_storeu_si128((__m128i *)(sbuf + 16), a); MIXI(_mm_stream_load_si128((__m128i *)(sbuf + 16))))

// ---- float (K_F32) ----
#define BLP(I) MIXPS(_mm_blend_ps(FA, FB, (I)));
TST(blend_ps, R16(BLP, 0))
TST(blendv_ps, MIXPS(_mm_blendv_ps(FA, FB, FC)))
TST(extract_ps, MIXS(_mm_extract_ps(FA, 0)); MIXS(_mm_extract_ps(FA, 1)); MIXS(_mm_extract_ps(FA, 3)))
#define INSP(I) MIXPS(_mm_insert_ps(FA, FB, (I)));
TST(insert_ps, R256(INSP))
#define DPP(I) MIXPSC(_mm_dp_ps(FA, FB, (I)));
TST(dp_ps, R256(DPP))
TST(floor_ceil_ps, MIXPS(_mm_floor_ps(FA)); MIXPS(_mm_ceil_ps(FA)); MIXPS(_mm_floor_ss(FA, FB)); MIXPS(_mm_ceil_ss(FA, FB)))
#define RNDP(I) MIXPS(_mm_round_ps(FA, (I))); MIXPS(_mm_round_ss(FA, FB, (I)));
TST(round_ps_imm, R4(RNDP, 0) R4(RNDP, 8) RNDP(9) RNDP(10) RNDP(11))
TST(round_ps_mxcsr, RNDP(4) RNDP(12) RNDP(7))

// ---- double (K_F64) ----
#define BLD(I) MIXPD(_mm_blend_pd(DA, DB, (I)));
TST(blend_pd, R4(BLD, 0))
TST(blendv_pd, MIXPD(_mm_blendv_pd(DA, DB, DC)))
#define DPD(I) MIXPDC(_mm_dp_pd(DA, DB, (I)));
TST(dp_pd, R256(DPD))
TST(floor_ceil_pd, MIXPD(_mm_floor_pd(DA)); MIXPD(_mm_ceil_pd(DA)); MIXPD(_mm_floor_sd(DA, DB)); MIXPD(_mm_ceil_sd(DA, DB)))
#define RNDD(I) MIXPD(_mm_round_pd(DA, (I))); MIXPD(_mm_round_sd(DA, DB, (I)));
TST(round_pd_imm, R4(RNDD, 0) R4(RNDD, 8) RNDD(9) RNDD(10) RNDD(11))
TST(round_pd_mxcsr, RNDD(4) RNDD(12))

struct Test {
  const char *name;
  void (*fn)(__m128i, __m128i, __m128i, uint64_t *);
  int kind, finite, iters_div, relate, mxcsr;
};
#define T(N, K, F, D, R) {#N, t_##N, K, F, D, R, 0}
#define TM(N, K, F, D, R) {#N, t_##N, K, F, D, R, 1}
static const struct Test tests[] = {
    T(blend_epi16, K_INT, 0, 1, 0),  T(blendv_epi8, K_INT, 0, 1, 0), T(cmpeq_epi64, K_INT, 0, 1, 1),
    T(cmpgt_epi64, K_INT, 0, 1, 1),  T(cvtepi8, K_INT, 0, 1, 0),     T(cvtepu8, K_INT, 0, 1, 0),
    T(cvtepi16, K_INT, 0, 1, 0),     T(cvtepu16, K_INT, 0, 1, 0),    T(extract_i, K_INT, 0, 1, 0),
    T(insert_i, K_INT, 0, 1, 0),     T(minmax_s, K_INT, 0, 1, 1),    T(minmax_u, K_INT, 0, 1, 1),
    T(phminposuw, K_INT, 0, 1, 0),   T(mpsadbw, K_INT, 0, 16, 0),    T(mul32, K_INT, 0, 1, 0),
    T(packus_epi32, K_INT, 0, 1, 0), T(ptest, K_INT, 0, 1, 1),       T(stream_load, K_INT, 0, 1, 0),
    T(blend_ps, K_F32, 0, 1, 0),     T(blendv_ps, K_F32, 0, 1, 0),   T(extract_ps, K_F32, 0, 1, 0),
    T(insert_ps, K_F32, 0, 16, 0),   T(dp_ps, K_F32, 1, 16, 0),      T(floor_ceil_ps, K_F32, 0, 1, 0),
    T(round_ps_imm, K_F32, 0, 1, 0), TM(round_ps_mxcsr, K_F32, 0, 1, 0),
    T(blend_pd, K_F64, 0, 1, 0),     T(blendv_pd, K_F64, 0, 1, 0),   T(dp_pd, K_F64, 1, 16, 0),
    T(floor_ceil_pd, K_F64, 0, 1, 0), T(round_pd_imm, K_F64, 0, 1, 0), TM(round_pd_mxcsr, K_F64, 0, 1, 0),
};
#define NT (sizeof tests / sizeof tests[0])

int main(void) {
  for (unsigned ti = 0; ti < NT; ti++) {
    const struct Test *t = &tests[ti];
    rng_state = 0x9E3779B97F4A7C15ull + ti * 0x1234567ull;
    uint64_t h = 0xCBF29CE484222325ull;
    int mx = t->mxcsr;
    unsigned modes = (mx
#ifdef SWAROG_NO_MXCSR_MODES
                      && 0
#endif
                      ) ? 4 : 1;
    unsigned saved = _mm_getcsr();
    for (unsigned md = 0; md < modes; md++) {
      if (mx) _mm_setcsr((saved & ~0x6000u) | (md << 13));
      for (int it = 0; it < ITERS / t->iters_div; it++) {
        uint64_t va[2], vb[2], vc[2];
        gen_vec(va, t->kind, t->finite);
        gen_vec(vb, t->kind, t->finite);
        gen_vec(vc, t->kind, t->finite);
        if (t->relate) switch (rnd() % 6) {
          case 0: vb[0] = va[0]; vb[1] = va[1]; break;
          case 1: vb[0] = va[0] & vc[0]; vb[1] = va[1] & vc[1]; break;
          case 2: vb[0] = ~va[0] & vc[0]; vb[1] = ~va[1] & vc[1]; break;
          case 3: vb[0] = ~va[0]; vb[1] = ~va[1]; break;
          case 4: vb[0] = va[0]; break;
          default: break;
        }
        t->fn(_mm_loadu_si128((__m128i *)va), _mm_loadu_si128((__m128i *)vb),
              _mm_loadu_si128((__m128i *)vc), &h);
      }
    }
    _mm_setcsr(saved);
    printf("%s %016llx\n", t->name, (unsigned long long)h);
  }
  return 0;
}
