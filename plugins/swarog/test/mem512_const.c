// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B mem512: constant operands. The pass runs after the optimizer has folded what it can, so
// lanes arrive as constants; the compiler must finish on the lowered code (LLVM 18 has not for some
// select and shift mixes) and the constant results must equal those of the same operation on
// operands read at run time.
#include "float512_common.h"
#ifdef SWAROG_NOLIBC
#define memcmp __builtin_memcmp
#endif

#define KF _mm512_setr_ps(1.0f, -2.5f, 65519.0f, 65520.0f, 1e-8f, -0.0f, 3e-5f, 5.9e-8f, 1e30f, -1e30f, 0.1f, 2.0f, 100.5f, -6e-8f, 4096.5f, 7.0f)
#define KD _mm512_setr_pd(1.0, -2.5, 1e300, -1e-300, 0.1, -0.0, 3.0, 1.0 / 3.0)
#define KH _mm256_setr_epi16(0x3C00, 0x7BFF, 0x0001, 0x8000, 0x7C00, 0x7E01, 0x7D01, 0xFC00, 0x03FF, 0x0400, 0x3555, -1, 0, 1, 0x4000, 0x1400)
#define KQ _mm256_setr_epi64x(0x7FFFFFFFFFFFFFFFll, -1, 0x20000000000001ll, 0)

__m128d cv_s2(__m128i, int) __asm__("llvm.x86.avx512.sitofp.round.v2f64.v2i64");
__m256d cv_u4d(__m256i, int) __asm__("llvm.x86.avx512.uitofp.round.v4f64.v4i64");
__m128 cv_s4f(__m256i, int) __asm__("llvm.x86.avx512.sitofp.round.v4f32.v4i64");

static int bad;
static float table[64];
// K: constants as written; R: the same constants through a volatile object
#define RD(T, v) ({ volatile T s_ = (v); T t_ = s_; t_; })
#define CMP(name, T, constant, runtime)                                            \
  __attribute__((noinline)) static void name(void) {                               \
    T c_ = constant, r_ = runtime;                                                 \
    if (memcmp(&c_, &r_, sizeof c_)) { printf("%s differs\n", #name); bad = 1; }   \
  }
#define PH(n, I)                                                                                   \
  CMP(ph512_##n, __m256i, _mm512_cvtps_ph(KF, I), _mm512_cvtps_ph(RD(__m512, KF), I))             \
  CMP(ph256_##n, __m128i, _mm256_maskz_cvtps_ph(0x5A, _mm512_castps512_ps256(KF), I),             \
      _mm256_maskz_cvtps_ph(0x5A, RD(__m256, _mm512_castps512_ps256(KF)), I))                     \
  CMP(ph128_##n, __m128i, _mm_mask_cvtps_ph(_mm_set1_epi16(7), 0x5, _mm512_castps512_ps128(KF), I), \
      _mm_mask_cvtps_ph(_mm_set1_epi16(7), 0x5, RD(__m128, _mm512_castps512_ps128(KF)), I))
PH(0, 0) PH(1, 1) PH(2, 2) PH(3, 3) PH(4, 4) PH(8, 8)
CMP(ps, __m512, _mm512_maskz_cvtph_ps(0xF7F7, KH), _mm512_maskz_cvtph_ps(0xF7F7, RD(__m256i, KH)))
CMP(f_ps, __m512, _mm512_fmadd_round_ps(KF, KF, KF, 9), _mm512_fmadd_round_ps(RD(__m512, KF), RD(__m512, KF), RD(__m512, KF), 9))
CMP(f_pd, __m512d, _mm512_fnmsub_round_pd(KD, KD, KD, 10), _mm512_fnmsub_round_pd(RD(__m512d, KD), RD(__m512d, KD), RD(__m512d, KD), 10))
CMP(f_as, __m512d, _mm512_fmaddsub_round_pd(KD, KD, KD, 11), _mm512_fmaddsub_round_pd(RD(__m512d, KD), RD(__m512d, KD), RD(__m512d, KD), 11))
CMP(f_ss, __m128, _mm_fmadd_round_ss(_mm512_castps512_ps128(KF), _mm512_castps512_ps128(KF), _mm512_castps512_ps128(KF), 8),
    _mm_fmadd_round_ss(RD(__m128, _mm512_castps512_ps128(KF)), RD(__m128, _mm512_castps512_ps128(KF)), RD(__m128, _mm512_castps512_ps128(KF)), 8))
CMP(f_sd, __m128d, _mm_fmsub_round_sd(_mm512_castpd512_pd128(KD), _mm512_castpd512_pd128(KD), _mm512_castpd512_pd128(KD), 9),
    _mm_fmsub_round_sd(RD(__m128d, _mm512_castpd512_pd128(KD)), RD(__m128d, _mm512_castpd512_pd128(KD)), RD(__m128d, _mm512_castpd512_pd128(KD)), 9))
CMP(s2, __m128d, cv_s2(_mm256_castsi256_si128(KQ), 4), cv_s2(RD(__m128i, _mm256_castsi256_si128(KQ)), 4))
CMP(u4d, __m256d, cv_u4d(KQ, 4), cv_u4d(RD(__m256i, KQ), 4))
CMP(s4f, __m128, cv_s4f(KQ, 4), cv_s4f(RD(__m256i, KQ), 4))
#define IX _mm512_setr_epi32(0, 1, 2, 3, 3, 2, 1, 0, 8, 9, 10, 11, 4, 4, 5, 5)
// run-tests-selftest.sh defines SWAROG_WRONG_CONSTANT: the constant side then takes one lane more, and
// the program must report it
#ifdef SWAROG_WRONG_CONSTANT
#define GATHER_MASK 0x5AF1
#else
#define GATHER_MASK 0x5AF0
#endif
CMP(gather, __m512, _mm512_mask_i32gather_ps(KF, GATHER_MASK, IX, table, 4),
    _mm512_mask_i32gather_ps(RD(__m512, KF), RD(int, 0x5AF0), RD(__m512i, IX), table, 4))
__attribute__((noinline)) static void scatter(void) {
  float a[16] = {0}, b[16] = {0};
  _mm512_mask_i32scatter_ps(a, 0x5AF7, IX, KF, 4);
  _mm512_mask_i32scatter_ps(b, RD(int, 0x5AF7), RD(__m512i, IX), RD(__m512, KF), 4);
  if (memcmp(a, b, sizeof a)) { printf("scatter differs\n"); bad = 1; }
}

int main(void) {
  for (int i = 0; i < 64; i++)
    table[i] = (float)i + 0.5f;
  ph512_0(); ph256_0(); ph128_0(); ph512_1(); ph256_1(); ph128_1(); ph512_2(); ph256_2(); ph128_2();
  ph512_3(); ph256_3(); ph128_3(); ph512_4(); ph256_4(); ph128_4(); ph512_8(); ph256_8(); ph128_8();
  ps(); f_ps(); f_pd(); f_as(); f_ss(); f_sd(); s2(); u4d(); s4f(); gather(); scatter();
  printf("%s\n", bad ? "FAIL" : "ok");
  return bad;
}
