// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: constant operands (as mem512_const.c): the compiler must finish on the lowered
// code, and the constant results must equal those of operands read at run time. No lane has two NaNs
// (which of them a folded operation keeps is the compiler's choice).
#include "float512_common.h"
#define H16(a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p)                                          \
  a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p
#define IA _mm512_set_epi16(H16(0x3C00, 0x7BFF, 0x0001, -0x8000, 0x7C00, 0x7E01, 0x7D01, -0x0400, 0x03FF, 0x0400, 0x3555, -1, 0, 1, 0x4000, 0x1400), \
                            H16(0x3C01, 0x43FF, 0x5BFF, 0x6400, 0x0C00, 0x2000, 0x7BFF, 0x4248, -0x4400, 0x0002, 0x8001 - 0x10000, 0x3800, 0x7C00, 0x7BFF, 0x0200, 0x4900))
#define IB _mm512_set_epi16(H16(0x3C00, 0x7BFF, 0x3800, 0x0000, -0x0400, 0x3C00, 0x4500, 0x7C00, 0x3555, 0x3BFF, 0x4200, 0x3C00, -0x8000, 0x7BFF, 0x0001, 0x6400), \
                            H16(0x4000, 0x3C00, 0x4000, 0x1400, 0x0C00, -0x2000, 0x0001, 0x4248, 0x4400, 0x0003, 0x0001, 0x3C00, 0x0000, -0x0401, 0x03FF, 0x7BFF))
#define KA _mm512_castsi512_ph(IA)
#define KB _mm512_castsi512_ph(IB)
#define KC _mm512_castsi512_ph(_mm512_xor_si512(IA, _mm512_set1_epi16(0x0421)))
#define XA _mm512_castph512_ph128(KA)
#define XB _mm512_castph512_ph128(KB)

static int bad;
// lane by lane; two NaNs count as equal: the front end folds an invalid operation on constants to
// +NaN where the instruction gives -NaN, and may move a negation onto a NaN, in the native build too
static int differs(const void *a, const void *b, unsigned size) {
  for (unsigned i = 0; i < size; i += 2) {
    unsigned short x, y;
    memcpy(&x, (const char *)a + i, 2);
    memcpy(&y, (const char *)b + i, 2);
    if (x != y && !((x & 0x7FFF) > 0x7C00 && (y & 0x7FFF) > 0x7C00))
      return 1;
  }
  return 0;
}
#define RD(T, v) ({ volatile T s_ = (v); T t_ = s_; t_; })
#define CMP(name, T, constant, runtime)                                            \
  __attribute__((noinline)) static void name(void) {                               \
    T c_ = constant, r_ = runtime;                                                 \
    if (differs(&c_, &r_, sizeof c_)) { printf("%s differs\n", #name); bad = 1; }   \
  }
#define RA RD(__m512h, KA)
#define RB RD(__m512h, KB)
#define RC RD(__m512h, KC)
#define BIN(op)                                                                                      \
  CMP(op##_cur, __m512h, _mm512_##op##_ph(KA, KB), _mm512_##op##_ph(RA, RB))                         \
  CMP(op##_up, __m512h, _mm512_##op##_round_ph(KA, KB, 10), _mm512_##op##_round_ph(RA, RB, 10))      \
  CMP(op##_one, __m512h, _mm512_##op##_round_ph(KA, RB, 9), _mm512_##op##_round_ph(RA, RB, 9))       \
  CMP(op##_sh, __m128h, _mm_##op##_round_sh(XA, XB, 8), _mm_##op##_round_sh(RD(__m128h, XA), RD(__m128h, XB), 8))
BIN(add) BIN(sub) BIN(mul) BIN(div)
#define UN(name, expr_c, expr_r) CMP(name, __m512h, expr_c, expr_r)
UN(sq, _mm512_sqrt_round_ph(KA, 8), _mm512_sqrt_round_ph(RA, 8))
UN(mi, _mm512_min_ph(KA, KB), _mm512_min_ph(RA, RB))
UN(ma, _mm512_max_ph(KA, KB), _mm512_max_ph(RA, RB))
UN(fm, _mm512_fmadd_ph(KA, KB, KC), _mm512_fmadd_ph(RA, RB, RC))
UN(fr, _mm512_fnmsub_round_ph(KA, KB, KC, 11), _mm512_fnmsub_round_ph(RA, RB, RC, 11))
UN(as, _mm512_fmaddsub_ph(KA, KB, KC), _mm512_fmaddsub_ph(RA, RB, RC))
UN(rs, _mm512_roundscale_ph(KA, 0x21), _mm512_roundscale_ph(RA, 0x21))
UN(rd, _mm512_reduce_ph(KA, 0x21), _mm512_reduce_ph(RA, 0x21))
UN(ge, _mm512_getexp_ph(KA), _mm512_getexp_ph(RA))
UN(gm, _mm512_getmant_ph(KA, _MM_MANT_NORM_p75_1p5, _MM_MANT_SIGN_nan),
   _mm512_getmant_ph(RA, _MM_MANT_NORM_p75_1p5, _MM_MANT_SIGN_nan))
UN(sc, _mm512_scalef_ph(KA, KB), _mm512_scalef_ph(RA, RB))
UN(rc, _mm512_rcp_ph(KA), _mm512_rcp_ph(RA))
UN(rq, _mm512_rsqrt_ph(KA), _mm512_rsqrt_ph(RA))

int main(void) {
#define RUN(n) n();
#define B4(op) RUN(op##_cur) RUN(op##_up) RUN(op##_one) RUN(op##_sh)
  for (int m = 0; m < 2; m++) { // nearest, then a mode the constants were not folded in
    _mm_setcsr(m ? 0x7F80 : 0x1F80);
    // folding happens in "nearest": compare under another mode only what names its rounding
    if (m == 0) {
      RUN(add_cur) RUN(sub_cur) RUN(mul_cur) RUN(div_cur) RUN(sq) RUN(mi) RUN(ma) RUN(fm) RUN(fr) RUN(as)
      RUN(rs) RUN(rd) RUN(ge) RUN(gm) RUN(sc) RUN(rc) RUN(rq) B4(add) B4(sub) B4(mul) B4(div)
    } else {
      RUN(add_up) RUN(sub_up) RUN(mul_up) RUN(div_up) RUN(add_one) RUN(div_one) RUN(add_sh) RUN(div_sh)
      RUN(sq) RUN(fr) RUN(mi) RUN(ma)
    }
  }
  _mm_setcsr(0x1F80);
  printf("constants %d\n", bad);
  return 0;
}
