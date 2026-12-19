// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog equivalence tests. Each test exercises one x86 intrinsic with random
// and edge-case inputs (fixed seed) and prints an FNV-1a hash of all result
// bytes. The same source is built natively for AVX2 (oracle, run under Intel
// SDE) and through the SWARog pass for lower CPUs; run-tests.sh compares the
// hashes line by line.
//
// Build with -mavx2 -mfma -mf16c at the front end in every case.

#ifdef SWAROG_NOLIBC
// Minimal declarations for targets where no C library headers exist (-m32).
typedef unsigned long long uint64_t;
typedef unsigned int uint32_t;
typedef unsigned short uint16_t;
typedef unsigned char uint8_t;
typedef signed char int8_t;
typedef int int32_t;
typedef long long int64_t;
int printf(const char *, ...);
#define memset __builtin_memset
#else
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#endif
#include <immintrin.h>

#ifndef ITERS
#define ITERS 100000
#endif

// ---------------------------------------------------------------- inputs ----
static uint64_t rng_state = 0x9E3779B97F4A7C15ull;
static uint64_t rnd(void) {
  uint64_t x = rng_state;
  x ^= x >> 12;
  x ^= x << 25;
  x ^= x >> 27;
  rng_state = x;
  return x * 0x2545F4914F6CDD1Dull;
}

static const uint64_t edge64[] = {
    0x0000000000000000ull, 0xFFFFFFFFFFFFFFFFull, 0x0101010101010101ull,
    0x7F7F7F7F7F7F7F7Full, 0x8080808080808080ull, 0x8181818181818181ull,
    0xFFFEFFFEFFFEFFFEull, 0x7FFF7FFF7FFF7FFFull, 0x8000800080008000ull,
    0x0001000100010001ull, 0x8000000080000000ull, 0x7FFFFFFF7FFFFFFFull,
    0x00000001FFFFFFFFull, 0x8000000000000000ull, 0x7FFFFFFFFFFFFFFFull,
    0x00FF00FF00FF00FFull, 0xFF00FF00FF00FF00ull, 0x807F807F807F807Full,
    0x7F807F807F807F80ull, 0xFF7FFF7FFF7FFF7Full, 0x3F8000003F800000ull,
    0xBF800000BF800000ull, 0x7F8000007F800000ull, 0x0080000000800000ull};
#define NEDGE64 (sizeof(edge64) / sizeof(edge64[0]))
static const uint8_t edge8[] = {0, 1, 2, 0x7E, 0x7F, 0x80, 0x81, 0xFE, 0xFF};

static uint64_t gen64(void) {
  uint64_t r = rnd();
  switch (r & 7) {
  case 0:
  case 1:
    return edge64[(r >> 8) % NEDGE64];
  case 2: { // bytewise edge mix
    uint64_t v = 0;
    for (int i = 0; i < 8; i++)
      v |= (uint64_t)edge8[rnd() % sizeof(edge8)] << (8 * i);
    return v;
  }
  case 3: // small values
    return (rnd() & 0x0F0F0F0F0F0F0F0Full);
  default:
    return rnd();
  }
}

static void gen_vec(uint64_t v[4]) {
  for (int i = 0; i < 4; i++)
    v[i] = gen64();
}

// Shift-count flavoured vector: lanes in 0..80 or around widths.
static const uint64_t cnt_edge[] = {0,  1,  7,  8,  15, 16, 31, 32, 33,
                                    63, 64, 65, 0xFFFFFFFFull, 0x100000000ull,
                                    0x8000000000000000ull, 0x80000000ull};
static void gen_cnt32(uint64_t v[4]) {
  for (int i = 0; i < 4; i++) {
    uint32_t lo = rnd() % 3 == 0 ? (uint32_t)cnt_edge[rnd() % 16] : (uint32_t)(rnd() % 80);
    uint32_t hi = rnd() % 3 == 0 ? (uint32_t)cnt_edge[rnd() % 16] : (uint32_t)(rnd() % 80);
    v[i] = lo | ((uint64_t)hi << 32);
  }
}
static void gen_cnt64(uint64_t v[4]) {
  for (int i = 0; i < 4; i++)
    v[i] = rnd() % 3 == 0 ? cnt_edge[rnd() % 16] : (rnd() % 80);
}
// low 64 bits are the count, upper garbage (xmm count operand)
static void gen_cntx(uint64_t v[4]) {
  v[0] = rnd() % 3 == 0 ? cnt_edge[rnd() % 16] : (rnd() % 80);
  v[1] = rnd();
  v[2] = rnd();
  v[3] = rnd();
}

static void sanitize_float(uint64_t v[4]) {
  uint32_t *f = (uint32_t *)v;
  for (int i = 0; i < 8; i++)
    if ((f[i] & 0x7F800000u) == 0x7F800000u)
      f[i] &= ~0x40000000u; // make it finite
}

// ---------------------------------------------------------------- tables ----
static uint8_t gtab[16384 + 64] __attribute__((aligned(64)));

#define TST(N, ...)                                                           \
  static void t_##N(__m256i a, __m256i b, __m256i c, uint8_t *o) {             \
    (void)a;                                                                   \
    (void)b;                                                                   \
    (void)c;                                                                   \
    __VA_ARGS__ \
  }
#define ST(v) _mm256_storeu_si256((__m256i *)o, (v));
#define ST128(v) _mm_storeu_si128((__m128i *)o, (v));
#define X(v) _mm256_castsi256_si128(v)
#define CF(v) _mm256_castsi256_ps(v)
#define FC(v) _mm256_castps_si256(v)

// AVX2 integer ---------------------------------------------------------------
TST(pmadd_ub_sw, ST(_mm256_maddubs_epi16(a, b)))
TST(pmadd_ub_sw_128, ST128(_mm_maddubs_epi16(X(a), X(b))))
TST(pmadd_wd, ST(_mm256_madd_epi16(a, b)))
TST(psign_b, ST(_mm256_sign_epi8(a, b)))
TST(psign_w, ST(_mm256_sign_epi16(a, b)))
TST(psign_d, ST(_mm256_sign_epi32(a, b)))
TST(psign_b_128, ST128(_mm_sign_epi8(X(a), X(b))))
TST(psign_w_128, ST128(_mm_sign_epi16(X(a), X(b))))
TST(psign_d_128, ST128(_mm_sign_epi32(X(a), X(b))))
TST(pshuf_b, ST(_mm256_shuffle_epi8(a, b)))
TST(pshuf_b_128, ST128(_mm_shuffle_epi8(X(a), X(b))))
TST(pavg_b, ST(_mm256_avg_epu8(a, b)))
TST(pavg_w, ST(_mm256_avg_epu16(a, b)))
TST(packsswb, ST(_mm256_packs_epi16(a, b)))
TST(packssdw, ST(_mm256_packs_epi32(a, b)))
TST(packuswb, ST(_mm256_packus_epi16(a, b)))
TST(packusdw, ST(_mm256_packus_epi32(a, b)))
TST(permd, ST(_mm256_permutevar8x32_epi32(a, b)))
TST(permps, ST(FC(_mm256_permutevar8x32_ps(CF(a), b))))
TST(pmovmskb, *(int *)o = _mm256_movemask_epi8(a);)
TST(psllv_d, ST(_mm256_sllv_epi32(a, b)))
TST(psllv_q, ST(_mm256_sllv_epi64(a, b)))
TST(psrlv_d, ST(_mm256_srlv_epi32(a, b)))
TST(psrlv_q, ST(_mm256_srlv_epi64(a, b)))
TST(psrav_d, ST(_mm256_srav_epi32(a, b)))
TST(psllv_d_128, ST128(_mm_sllv_epi32(X(a), X(b))))
TST(psllv_q_128, ST128(_mm_sllv_epi64(X(a), X(b))))
TST(psrlv_d_128, ST128(_mm_srlv_epi32(X(a), X(b))))
TST(psrlv_q_128, ST128(_mm_srlv_epi64(X(a), X(b))))
TST(psrav_d_128, ST128(_mm_srav_epi32(X(a), X(b))))
TST(psll_w, ST(_mm256_sll_epi16(a, X(b))))
TST(psll_d, ST(_mm256_sll_epi32(a, X(b))))
TST(psll_q, ST(_mm256_sll_epi64(a, X(b))))
TST(psrl_w, ST(_mm256_srl_epi16(a, X(b))))
TST(psrl_d, ST(_mm256_srl_epi32(a, X(b))))
TST(psrl_q, ST(_mm256_srl_epi64(a, X(b))))
TST(psra_w, ST(_mm256_sra_epi16(a, X(b))))
TST(psra_d, ST(_mm256_sra_epi32(a, X(b))))
// shifts by a runtime int count (pslli family with non-constant count)
#define VCNT ((int)_mm256_extract_epi32(b, 0))
TST(pslli_w, ST(_mm256_slli_epi16(a, VCNT)))
TST(pslli_d, ST(_mm256_slli_epi32(a, VCNT)))
TST(pslli_q, ST(_mm256_slli_epi64(a, VCNT)))
TST(psrli_w, ST(_mm256_srli_epi16(a, VCNT)))
TST(psrli_d, ST(_mm256_srli_epi32(a, VCNT)))
TST(psrli_q, ST(_mm256_srli_epi64(a, VCNT)))
TST(psrai_w, ST(_mm256_srai_epi16(a, VCNT)))
TST(psrai_d, ST(_mm256_srai_epi32(a, VCNT)))
// constant counts, including >= element width
TST(pslli_const, {
  __m256i r = _mm256_slli_epi16(a, 3);
  r = _mm256_xor_si256(r, _mm256_slli_epi32(a, 31));
  r = _mm256_xor_si256(r, _mm256_slli_epi32(b, 32));
  r = _mm256_xor_si256(r, _mm256_slli_epi64(a, 63));
  r = _mm256_xor_si256(r, _mm256_slli_epi64(b, 64));
  r = _mm256_xor_si256(r, _mm256_slli_epi16(b, 16));
  r = _mm256_xor_si256(r, _mm256_slli_epi16(c, 0));
  ST(r);
})
TST(psrli_const, {
  __m256i r = _mm256_srli_epi16(a, 3);
  r = _mm256_xor_si256(r, _mm256_srli_epi32(a, 31));
  r = _mm256_xor_si256(r, _mm256_srli_epi32(b, 32));
  r = _mm256_xor_si256(r, _mm256_srli_epi64(a, 63));
  r = _mm256_xor_si256(r, _mm256_srli_epi64(b, 64));
  r = _mm256_xor_si256(r, _mm256_srli_epi16(b, 255));
  ST(r);
})
TST(psrai_const, {
  __m256i r = _mm256_srai_epi16(a, 3);
  r = _mm256_xor_si256(r, _mm256_srai_epi32(a, 31));
  r = _mm256_xor_si256(r, _mm256_srai_epi32(b, 32));
  r = _mm256_xor_si256(r, _mm256_srai_epi16(b, 16));
  r = _mm256_xor_si256(r, _mm256_srai_epi16(c, 200));
  ST(r);
})
TST(phadd_w, ST(_mm256_hadd_epi16(a, b)))
TST(phadd_d, ST(_mm256_hadd_epi32(a, b)))
TST(phadd_sw, ST(_mm256_hadds_epi16(a, b)))
TST(phsub_w, ST(_mm256_hsub_epi16(a, b)))
TST(phsub_d, ST(_mm256_hsub_epi32(a, b)))
TST(phsub_sw, ST(_mm256_hsubs_epi16(a, b)))
TST(phadd_w_128, ST128(_mm_hadd_epi16(X(a), X(b))))
TST(phadd_d_128, ST128(_mm_hadd_epi32(X(a), X(b))))
TST(phadd_sw_128, ST128(_mm_hadds_epi16(X(a), X(b))))
TST(phsub_w_128, ST128(_mm_hsub_epi16(X(a), X(b))))
TST(phsub_d_128, ST128(_mm_hsub_epi32(X(a), X(b))))
TST(phsub_sw_128, ST128(_mm_hsubs_epi16(X(a), X(b))))
TST(psad_bw, ST(_mm256_sad_epu8(a, b)))
TST(pmul_hr_sw, ST(_mm256_mulhrs_epi16(a, b)))
TST(pmul_hr_sw_128, ST128(_mm_mulhrs_epi16(X(a), X(b))))
TST(pblendvb, ST(_mm256_blendv_epi8(a, b, c)))
TST(pmulh_w, ST(_mm256_mulhi_epi16(a, b)))
TST(pmulhu_w, ST(_mm256_mulhi_epu16(a, b)))
TST(mpsadbw_0, ST(_mm256_mpsadbw_epu8(a, b, 0)))
TST(mpsadbw_5, ST(_mm256_mpsadbw_epu8(a, b, 5)))
TST(mpsadbw_6, ST(_mm256_mpsadbw_epu8(a, b, 6)))
TST(mpsadbw_15, ST(_mm256_mpsadbw_epu8(a, b, 15)))
TST(mpsadbw_45, ST(_mm256_mpsadbw_epu8(a, b, 45)))
TST(mpsadbw_27, ST(_mm256_mpsadbw_epu8(a, b, 27)))
TST(vperm2i128_20, ST(_mm256_permute2x128_si256(a, b, 0x20)))
TST(vperm2i128_31, ST(_mm256_permute2x128_si256(a, b, 0x31)))
TST(vperm2i128_13, ST(_mm256_permute2x128_si256(a, b, 0x13)))
TST(vperm2i128_88, ST(_mm256_permute2x128_si256(a, b, 0x88)))
TST(vperm2i128_81, ST(_mm256_permute2x128_si256(a, b, 0x81)))
TST(vperm2i128_08, ST(_mm256_permute2x128_si256(a, b, 0x08)))

// masked loads / stores -------------------------------------------------------
TST(maskload_d, {
  uint8_t buf[80];
  _mm256_storeu_si256((__m256i *)buf, a);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  ST(_mm256_maskload_epi32((const int *)(buf + 3), b));
})
TST(maskload_q, {
  uint8_t buf[80];
  _mm256_storeu_si256((__m256i *)buf, a);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  ST(_mm256_maskload_epi64((const long long *)(buf + 5), b));
})
TST(maskload_d_128, {
  uint8_t buf[80];
  _mm256_storeu_si256((__m256i *)buf, a);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  ST128(_mm_maskload_epi32((const int *)(buf + 1), X(b)));
})
TST(maskload_q_128, {
  uint8_t buf[80];
  _mm256_storeu_si256((__m256i *)buf, a);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  ST128(_mm_maskload_epi64((const long long *)(buf + 7), X(b)));
})
TST(maskstore_d, {
  uint8_t buf[64];
  _mm256_storeu_si256((__m256i *)buf, c);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  _mm256_maskstore_epi32((int *)(buf + 2), b, a);
  __builtin_memcpy(o, buf, 64);
})
TST(maskstore_q, {
  uint8_t buf[64];
  _mm256_storeu_si256((__m256i *)buf, c);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  _mm256_maskstore_epi64((long long *)(buf + 6), b, a);
  __builtin_memcpy(o, buf, 64);
})
TST(maskstore_d_128, {
  uint8_t buf[64];
  _mm256_storeu_si256((__m256i *)buf, c);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  _mm_maskstore_epi32((int *)(buf + 4), X(b), X(a));
  __builtin_memcpy(o, buf, 64);
})
TST(maskstore_q_128, {
  uint8_t buf[64];
  _mm256_storeu_si256((__m256i *)buf, c);
  _mm256_storeu_si256((__m256i *)(buf + 32), c);
  _mm_maskstore_epi64((long long *)(buf + 1), X(b), X(a));
  __builtin_memcpy(o, buf, 64);
})

// gathers: masked-off lanes get garbage indices that must never be accessed --
// mb = width in bits of the mask lanes of the gather (32 or 64); the index
// lane i is valid iff the sign bit of mask lane i is set.
static int mask_sign(const uint8_t *m, int i, int mb) {
  return mb == 32 ? (int)(((const uint32_t *)m)[i] >> 31) : (int)(((const uint64_t *)m)[i] >> 63);
}
static __m256i gidx32(__m256i b, __m256i m, int mb) {
  uint32_t ib[8], r[8];
  uint8_t im[32];
  _mm256_storeu_si256((__m256i *)ib, b);
  _mm256_storeu_si256((__m256i *)im, m);
  for (int i = 0; i < 8; i++)
    r[i] = mask_sign(im, i, mb) ? (ib[i] & 0x7FF) : (ib[i] | 0x40000000u);
  return _mm256_loadu_si256((const __m256i *)r);
}
static __m256i gidx64(__m256i b, __m256i m, int mb) {
  uint64_t ib[4], r[4];
  uint8_t im[32];
  _mm256_storeu_si256((__m256i *)ib, b);
  _mm256_storeu_si256((__m256i *)im, m);
  for (int i = 0; i < 4; i++)
    r[i] = mask_sign(im, i, mb) ? (ib[i] & 0x7FF) : (ib[i] | 0x4000000000000000ull);
  return _mm256_loadu_si256((const __m256i *)r);
}
TST(gather_d_ps_256, ST(FC(_mm256_mask_i32gather_ps(CF(a), (const float *)gtab, gidx32(b, c, 32), CF(c), 4))))
TST(gather_d_d_256, ST(_mm256_mask_i32gather_epi32(a, (const int *)gtab, gidx32(b, c, 32), c, 4)))
TST(gather_d_ps_128, ST128(_mm_castps_si128(_mm_mask_i32gather_ps(_mm_castsi128_ps(X(a)), (const float *)gtab, X(gidx32(b, c, 32)), _mm_castsi128_ps(X(c)), 4))))
TST(gather_d_d_scale1, ST(_mm256_mask_i32gather_epi32(a, (const int *)(gtab + 1), gidx32(b, c, 32), c, 1)))
TST(gather_d_pd_256, ST(_mm256_castpd_si256(_mm256_mask_i32gather_pd(_mm256_castsi256_pd(a), (const double *)gtab, X(gidx32(b, c, 64)), _mm256_castsi256_pd(c), 8))))
TST(gather_d_q_256, ST(_mm256_mask_i32gather_epi64(a, (const long long *)gtab, X(gidx32(b, c, 64)), c, 8)))
TST(gather_q_q_256, ST(_mm256_mask_i64gather_epi64(a, (const long long *)gtab, gidx64(b, c, 64), c, 8)))
TST(gather_q_pd_256, ST(_mm256_castpd_si256(_mm256_mask_i64gather_pd(_mm256_castsi256_pd(a), (const double *)gtab, gidx64(b, c, 64), _mm256_castsi256_pd(c), 8))))
TST(gather_q_ps_256, ST128(_mm_castps_si128(_mm256_mask_i64gather_ps(_mm_castsi128_ps(X(a)), (const float *)gtab, gidx64(b, c, 32), _mm_castsi128_ps(X(c)), 4))))
TST(gather_q_d_256, ST128(_mm256_mask_i64gather_epi32(X(a), (const int *)gtab, gidx64(b, c, 32), X(c), 4)))
TST(gather_q_d_128, ST128(_mm_mask_i64gather_epi32(X(a), (const int *)gtab, X(gidx64(b, c, 32)), X(c), 4)))
TST(gather_q_ps_128, ST128(_mm_castps_si128(_mm_mask_i64gather_ps(_mm_castsi128_ps(X(a)), (const float *)gtab, X(gidx64(b, c, 32)), _mm_castsi128_ps(X(c)), 4))))
TST(gather_d_q_128, ST128(_mm_mask_i32gather_epi64(X(a), (const long long *)gtab, X(gidx32(b, c, 64)), X(c), 8)))
TST(gather_q_q_128, ST128(_mm_mask_i64gather_epi64(X(a), (const long long *)gtab, X(gidx64(b, c, 64)), X(c), 8)))
TST(gather_d_d_128, ST128(_mm_mask_i32gather_epi32(X(a), (const int *)gtab, X(gidx32(b, c, 32)), X(c), 4)))
TST(gather_d_pd_128, ST128(_mm_castpd_si128(_mm_mask_i32gather_pd(_mm_castsi128_pd(X(a)), (const double *)gtab, X(gidx32(b, c, 64)), _mm_castsi128_pd(X(c)), 8))))
TST(gather_q_pd_128, ST128(_mm_castpd_si128(_mm_mask_i64gather_pd(_mm_castsi128_pd(X(a)), (const double *)gtab, X(gidx64(b, c, 64)), _mm_castsi128_pd(X(c)), 8))))

// AVX1 / F16C / FMA (matter for targets below AVX) ---------------------------
TST(avx_max_ps_256, ST(FC(_mm256_max_ps(CF(a), CF(b)))))
TST(avx_min_ps_256, ST(FC(_mm256_min_ps(CF(a), CF(b)))))
TST(avx_max_pd_256, ST(_mm256_castpd_si256(_mm256_max_pd(_mm256_castsi256_pd(a), _mm256_castsi256_pd(b)))))
TST(avx_round_ps_nearest, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC))))
TST(avx_round_ps_floor, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC))))
TST(avx_round_ps_ceil, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_POS_INF | _MM_FROUND_NO_EXC))))
TST(avx_round_ps_trunc, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC))))
// Without _MM_FROUND_NO_EXC (imm 0..3) and with the current direction (imm 4): clang 23
// turns imm 8..11 into generic llvm.roundeven/floor/ceil/trunc, these stay llvm.x86.avx.round.ps.256
// on every LLVM version, so the lowering keeps its equivalence coverage.
TST(avx_round_ps_nearest_exc, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_NEAREST_INT))))
TST(avx_round_ps_floor_exc, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_NEG_INF))))
TST(avx_round_ps_ceil_exc, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_POS_INF))))
TST(avx_round_ps_trunc_exc, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_TO_ZERO))))
TST(avx_round_ps_cur, ST(FC(_mm256_round_ps(CF(a), _MM_FROUND_CUR_DIRECTION))))
TST(avx_min_pd_256, ST(_mm256_castpd_si256(_mm256_min_pd(_mm256_castsi256_pd(a), _mm256_castsi256_pd(b)))))
TST(avx_round_pd_floor_exc, ST(_mm256_castpd_si256(_mm256_round_pd(_mm256_castsi256_pd(a), _MM_FROUND_TO_NEG_INF))))
TST(avx_round_pd_cur, ST(_mm256_castpd_si256(_mm256_round_pd(_mm256_castsi256_pd(a), _MM_FROUND_CUR_DIRECTION))))
TST(avx_cvt_ps2dq_256, ST(_mm256_cvtps_epi32(CF(a))))
TST(vcvtps2ph_128, ST128(_mm_cvtps_ph(_mm_castsi128_ps(X(a)), 0)))
TST(vcvtps2ph_256, ST128(_mm256_cvtps_ph(CF(a), 0)))
TST(vcvtph2ps_128, ST128(_mm_castps_si128(_mm_cvtph_ps(X(a)))))
TST(vcvtph2ps_256, ST(FC(_mm256_cvtph_ps(X(a)))))
TST(fma_fmadd_ps_256, ST(FC(_mm256_fmadd_ps(CF(a), CF(b), CF(c)))))
TST(fma_fmsub_ps_256, ST(FC(_mm256_fmsub_ps(CF(a), CF(b), CF(c)))))
TST(fma_fnmadd_ps_256, ST(FC(_mm256_fnmadd_ps(CF(a), CF(b), CF(c)))))
TST(fma_fnmsub_ps_256, ST(FC(_mm256_fnmsub_ps(CF(a), CF(b), CF(c)))))
TST(fma_fmadd_pd_256, ST(_mm256_castpd_si256(_mm256_fmadd_pd(_mm256_castsi256_pd(a), _mm256_castsi256_pd(b), _mm256_castsi256_pd(c)))))
TST(fma_fmadd_ps_128, ST128(_mm_castps_si128(_mm_fmadd_ps(_mm_castsi128_ps(X(a)), _mm_castsi128_ps(X(b)), _mm_castsi128_ps(X(c))))))
// a*b+c written as plain C: clang contracts to fmuladd with -mfma; the pass
// must keep the single-rounding behaviour (fmuladd -> fma).
TST(contract_fmuladd, {
  __m256 x = CF(a), y = CF(b), z = CF(c);
  ST(FC(x * y + z));
})

// generic-IR sanity (no llvm.x86 intrinsic; validates legalization) ----------
TST(g_mullo_epi32, ST(_mm256_mullo_epi32(a, b)))
TST(g_adds_epu8, ST(_mm256_adds_epu8(a, b)))
TST(g_subs_epi16, ST(_mm256_subs_epi16(a, b)))
TST(g_cmpgt_epi8, ST(_mm256_cmpgt_epi8(a, b)))
TST(g_mul_epu32, ST(_mm256_mul_epu32(a, b)))
TST(g_unpacklo_epi8, ST(_mm256_unpacklo_epi8(a, b)))
TST(g_alignr_epi8_5, ST(_mm256_alignr_epi8(a, b, 5)))
TST(g_abs_epi16, ST(_mm256_abs_epi16(a)))
TST(g_max_epu8, ST(_mm256_max_epu8(a, b)))
TST(g_cvtepi8_epi16, ST(_mm256_cvtepi8_epi16(X(a))))
TST(g_cvtepu8_epi32, ST(_mm256_cvtepu8_epi32(X(a))))
TST(g_hadd_via_reduce, {
  // typical ggml horizontal sum pattern
  __m128i s = _mm_add_epi32(_mm256_castsi256_si128(a), _mm256_extracti128_si256(a, 1));
  s = _mm_add_epi32(s, _mm_shuffle_epi32(s, 0x4E));
  s = _mm_add_epi32(s, _mm_shuffle_epi32(s, 0xB1));
  ST128(s);
})

enum Gen { G_NORM = 0, G_CNT32, G_CNT64, G_CNTX, G_FLOAT };
struct Test {
  const char *name;
  void (*fn)(__m256i, __m256i, __m256i, uint8_t *);
  int gen_b;   // how to generate b
  int finite;  // sanitize all float inputs
};
#define N(x) #x, t_##x
static const struct Test tests[] = {
    {N(pmadd_ub_sw), G_NORM, 0},   {N(pmadd_ub_sw_128), G_NORM, 0},
    {N(pmadd_wd), G_NORM, 0},      {N(psign_b), G_NORM, 0},
    {N(psign_w), G_NORM, 0},       {N(psign_d), G_NORM, 0},
    {N(psign_b_128), G_NORM, 0},   {N(psign_w_128), G_NORM, 0},
    {N(psign_d_128), G_NORM, 0},   {N(pshuf_b), G_NORM, 0},
    {N(pshuf_b_128), G_NORM, 0},   {N(pavg_b), G_NORM, 0},
    {N(pavg_w), G_NORM, 0},        {N(packsswb), G_NORM, 0},
    {N(packssdw), G_NORM, 0},      {N(packuswb), G_NORM, 0},
    {N(packusdw), G_NORM, 0},      {N(permd), G_NORM, 0},
    {N(permps), G_NORM, 0},        {N(pmovmskb), G_NORM, 0},
    {N(psllv_d), G_CNT32, 0},      {N(psllv_q), G_CNT64, 0},
    {N(psrlv_d), G_CNT32, 0},      {N(psrlv_q), G_CNT64, 0},
    {N(psrav_d), G_CNT32, 0},      {N(psllv_d_128), G_CNT32, 0},
    {N(psllv_q_128), G_CNT64, 0},  {N(psrlv_d_128), G_CNT32, 0},
    {N(psrlv_q_128), G_CNT64, 0},  {N(psrav_d_128), G_CNT32, 0},
    {N(psll_w), G_CNTX, 0},        {N(psll_d), G_CNTX, 0},
    {N(psll_q), G_CNTX, 0},        {N(psrl_w), G_CNTX, 0},
    {N(psrl_d), G_CNTX, 0},        {N(psrl_q), G_CNTX, 0},
    {N(psra_w), G_CNTX, 0},        {N(psra_d), G_CNTX, 0},
    {N(pslli_w), G_CNT32, 0},      {N(pslli_d), G_CNT32, 0},
    {N(pslli_q), G_CNT32, 0},      {N(psrli_w), G_CNT32, 0},
    {N(psrli_d), G_CNT32, 0},      {N(psrli_q), G_CNT32, 0},
    {N(psrai_w), G_CNT32, 0},      {N(psrai_d), G_CNT32, 0},
    {N(pslli_const), G_NORM, 0},   {N(psrli_const), G_NORM, 0},
    {N(psrai_const), G_NORM, 0},   {N(phadd_w), G_NORM, 0},
    {N(phadd_d), G_NORM, 0},       {N(phadd_sw), G_NORM, 0},
    {N(phsub_w), G_NORM, 0},       {N(phsub_d), G_NORM, 0},
    {N(phsub_sw), G_NORM, 0},      {N(phadd_w_128), G_NORM, 0},
    {N(phadd_d_128), G_NORM, 0},   {N(phadd_sw_128), G_NORM, 0},
    {N(phsub_w_128), G_NORM, 0},   {N(phsub_d_128), G_NORM, 0},
    {N(phsub_sw_128), G_NORM, 0},  {N(psad_bw), G_NORM, 0},
    {N(pmul_hr_sw), G_NORM, 0},    {N(pmul_hr_sw_128), G_NORM, 0},
    {N(pmulh_w), G_NORM, 0},       {N(pmulhu_w), G_NORM, 0},
    {N(mpsadbw_0), G_NORM, 0},     {N(mpsadbw_5), G_NORM, 0},
    {N(mpsadbw_6), G_NORM, 0},     {N(mpsadbw_15), G_NORM, 0},
    {N(mpsadbw_45), G_NORM, 0},    {N(mpsadbw_27), G_NORM, 0},
    {N(pblendvb), G_NORM, 0},      {N(vperm2i128_20), G_NORM, 0},
    {N(vperm2i128_31), G_NORM, 0}, {N(vperm2i128_13), G_NORM, 0},
    {N(vperm2i128_88), G_NORM, 0}, {N(vperm2i128_81), G_NORM, 0},
    {N(vperm2i128_08), G_NORM, 0}, {N(maskload_d), G_NORM, 0},
    {N(maskload_q), G_NORM, 0},    {N(maskload_d_128), G_NORM, 0},
    {N(maskload_q_128), G_NORM, 0},{N(maskstore_d), G_NORM, 0},
    {N(maskstore_q), G_NORM, 0},   {N(maskstore_d_128), G_NORM, 0},
    {N(maskstore_q_128), G_NORM, 0},
    {N(gather_d_ps_256), G_NORM, 0}, {N(gather_d_d_256), G_NORM, 0},
    {N(gather_d_ps_128), G_NORM, 0}, {N(gather_d_d_scale1), G_NORM, 0},
    {N(gather_d_pd_256), G_NORM, 0}, {N(gather_d_q_256), G_NORM, 0},
    {N(gather_q_q_256), G_NORM, 0},  {N(gather_q_pd_256), G_NORM, 0},
    {N(gather_q_ps_256), G_NORM, 0}, {N(gather_q_d_256), G_NORM, 0},
    {N(gather_q_d_128), G_NORM, 0},  {N(gather_q_ps_128), G_NORM, 0},
    {N(gather_d_q_128), G_NORM, 0},  {N(gather_q_q_128), G_NORM, 0},
    {N(avx_max_ps_256), G_NORM, 0},  {N(avx_min_ps_256), G_NORM, 0},
    {N(avx_max_pd_256), G_NORM, 0},
    {N(avx_round_ps_nearest), G_NORM, 0}, {N(avx_round_ps_floor), G_NORM, 0},
    {N(avx_round_ps_ceil), G_NORM, 0},    {N(avx_round_ps_trunc), G_NORM, 0},
    {N(avx_round_ps_nearest_exc), G_NORM, 0}, {N(avx_round_ps_floor_exc), G_NORM, 0},
    {N(avx_round_ps_ceil_exc), G_NORM, 0},    {N(avx_round_ps_trunc_exc), G_NORM, 0},
    {N(avx_round_ps_cur), G_NORM, 0},
    {N(avx_cvt_ps2dq_256), G_NORM, 0},
    {N(vcvtps2ph_128), G_NORM, 0},   {N(vcvtps2ph_256), G_NORM, 0},
    {N(vcvtph2ps_128), G_NORM, 0},   {N(vcvtph2ps_256), G_NORM, 0},
    // finite-input variants (the NaN rules of FMA are tested in fp_equiv.c,
    // against a fixed-form oracle; see docs/fixes-2026-12.md)
    {N(fma_fmadd_ps_256), G_NORM, 1}, {N(fma_fmsub_ps_256), G_NORM, 1},
    {N(fma_fnmadd_ps_256), G_NORM, 1}, {N(fma_fnmsub_ps_256), G_NORM, 1},
    {N(fma_fmadd_pd_256), G_NORM, 2},  {N(fma_fmadd_ps_128), G_NORM, 1},
    {N(contract_fmuladd), G_NORM, 1},
    {N(g_mullo_epi32), G_NORM, 0},   {N(g_adds_epu8), G_NORM, 0},
    {N(g_subs_epi16), G_NORM, 0},    {N(g_cmpgt_epi8), G_NORM, 0},
    {N(g_mul_epu32), G_NORM, 0},
    {N(g_unpacklo_epi8), G_NORM, 0}, {N(g_alignr_epi8_5), G_NORM, 0},
    {N(g_abs_epi16), G_NORM, 0},     {N(g_max_epu8), G_NORM, 0},
    {N(g_cvtepi8_epi16), G_NORM, 0}, {N(g_cvtepu8_epi32), G_NORM, 0},
    {N(g_hadd_via_reduce), G_NORM, 0},
    // appended: a test's random seed is its index
    {N(gather_d_d_128), G_NORM, 0},  {N(gather_d_pd_128), G_NORM, 0},
    {N(gather_q_pd_128), G_NORM, 0}, {N(avx_min_pd_256), G_NORM, 0},
    {N(avx_round_pd_floor_exc), G_NORM, 0}, {N(avx_round_pd_cur), G_NORM, 0},
};
#define NTESTS (sizeof(tests) / sizeof(tests[0]))

static uint64_t fnv(uint64_t h, const uint8_t *p, int n) {
  for (int i = 0; i < n; i++) {
    h ^= p[i];
    h *= 0x100000001B3ull;
  }
  return h;
}

static void run_one(const struct Test *t, uint64_t *h, __m256i a, __m256i b, __m256i c) {
  uint8_t out[64];
  memset(out, 0, sizeof out);
  t->fn(a, b, c, out);
  *h = fnv(*h, out, 64);
}

static void sanit_v(const struct Test *t, uint64_t v[4]) {
  if (t->finite == 1)
    sanitize_float(v);
  else if (t->finite == 2)
    for (int i = 0; i < 4; i++)
      if ((v[i] & 0x7FF0000000000000ull) == 0x7FF0000000000000ull)
        v[i] &= ~0x4000000000000000ull;
}

int main(void) {
  for (unsigned i = 0; i < sizeof gtab; i++)
    gtab[i] = (uint8_t)(rnd() >> 24);
  for (unsigned ti = 0; ti < NTESTS; ti++) {
    const struct Test *t = &tests[ti];
    rng_state = 0x9E3779B97F4A7C15ull + ti * 0x1234567ull; // per-test seed
    uint64_t h = 0xCBF29CE484222325ull;
    // phase 1: random + edge vectors
    for (int it = 0; it < ITERS; it++) {
      uint64_t va[4], vb[4], vc[4];
      gen_vec(va);
      switch (t->gen_b) {
      case G_CNT32: gen_cnt32(vb); break;
      case G_CNT64: gen_cnt64(vb); break;
      case G_CNTX: gen_cntx(vb); break;
      default: gen_vec(vb); break;
      }
      gen_vec(vc);
      sanit_v(t, va); sanit_v(t, vb); sanit_v(t, vc);
      run_one(t, &h, _mm256_loadu_si256((__m256i *)va),
              _mm256_loadu_si256((__m256i *)vb), _mm256_loadu_si256((__m256i *)vc));
    }
    // phase 2: every (x,y) byte pair broadcast (covers all u8*s8 products)
    if (t->gen_b == G_NORM && !t->finite)
      for (int k = 0; k < 65536; k++) {
        __m256i a = _mm256_set1_epi8((char)(k & 255));
        __m256i b = _mm256_set1_epi8((char)(k >> 8));
        uint64_t vc[4];
        gen_vec(vc);
        run_one(t, &h, a, b, _mm256_loadu_si256((__m256i *)vc));
      }
    // phase 3: 32-bit and 16-bit edge cross product, broadcast
    static const uint32_t e32[] = {0, 1, 0xFFFFFFFFu, 0x7FFFFFFFu, 0x80000000u,
                                   0x80000001u, 0x7FFF, 0x8000, 0xFFFF,
                                   0x00018000u, 0x80008000u, 0x7FFF7FFFu,
                                   0x3F800000u, 0x80, 0xFF, 31, 32, 64};
    if (!t->finite && t->gen_b == G_NORM)
      for (unsigned i = 0; i < sizeof e32 / 4; i++)
        for (unsigned j = 0; j < sizeof e32 / 4; j++) {
          uint64_t vc[4];
          gen_vec(vc);
          run_one(t, &h, _mm256_set1_epi32((int)e32[i]), _mm256_set1_epi32((int)e32[j]),
                  _mm256_loadu_si256((__m256i *)vc));
        }
    printf("%s %016llx\n", t->name, (unsigned long long)h);
  }
  return 0;
}
