// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AVX512-FP16 against an integer model (fp16_ref.h), 287 kernels: runs on any processor when lowered, and natively on a
// real one: clang -O2 -mavx512fp16 -mavx512vl -mavx512bw -mavx512dq -fno-math-errno fp16_self.c -o fp16_self -lm
// Arguments: iterations (default 2000; from 8192 on every half was a first operand in every rounding mode), 1 for a
// -ffast-math build (leaves the generic operations out), the name of one kernel. Exit 0: no difference.
#include <immintrin.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "fp16_ref.h"
#define NI __attribute__((noinline)) static
typedef struct { u16 a[32], b[32], c[32]; union { u64 q[8]; u32 d[16]; u16 w[32]; } i; u32 m; int rc, daz; } In;
typedef union { u16 h[32]; u32 d[16]; u64 q[8]; } Out;
#define A _mm512_loadu_ph(x->a)
#define B _mm512_loadu_ph(x->b)
#define C _mm512_loadu_ph(x->c)
#define As _mm_loadu_ph(x->a)
#define Bs _mm_loadu_ph(x->b)
#define Cs _mm_loadu_ph(x->c)
#define I _mm512_loadu_si512(x->i.q)
#define ST(e) do { __auto_type r_ = e; memcpy(o, &r_, sizeof r_); } while (0)
#define SAE 8
/* flags: 1 needs MXCSR rounding, 2 generic IR in clang (may change under fast-math), 4 plain C (default environment only), 8 skip when two NaNs in a lane */
typedef struct { const char *n; int fl; void (*f)(const In *, Out *); void (*r)(const In *, Out *); int un; } K;
#define EACH(n) for (int k = 0; k < (n); k++)
#define KERN(nm, e, body) NI void f_##nm(const In *x, Out *o) { ST(e); } static void w_##nm(const In *x, Out *o) { body; }
#define a_ x->a[k]
#define b_ x->b[k]
#define c_ x->c[k]
#define UP(e) (memcpy(o->h, x->a, 16), o->h[0] = (e))
#define M(k) (x->m >> (k) & 1)
/* packed and scalar two-operand forms in every rounding */
#define BIN(op, R) \
  KERN(op, _mm512_##op##_ph(A, B), EACH(32) o->h[k] = r_##R(a_, b_, x->rc)) \
  KERN(op##r0, _mm512_##op##_round_ph(A, B, 8), EACH(32) o->h[k] = r_##R(a_, b_, 0)) KERN(op##r1, _mm512_##op##_round_ph(A, B, 9), EACH(32) o->h[k] = r_##R(a_, b_, 1)) \
  KERN(op##r2, _mm512_mask_##op##_round_ph(C, x->m, A, B, 10), EACH(32) o->h[k] = M(k) ? r_##R(a_, b_, 2) : c_) KERN(op##r3, _mm512_maskz_##op##_round_ph(x->m, A, B, 11), EACH(32) o->h[k] = M(k) ? r_##R(a_, b_, 3) : 0) \
  KERN(op##s, _mm_##op##_sh(As, Bs), UP(r_##R(x->a[0], x->b[0], x->rc))) KERN(op##sm, _mm_mask_##op##_round_sh(Cs, x->m, As, Bs, 9), UP(M(0) ? r_##R(x->a[0], x->b[0], 1) : x->c[0])) \
  KERN(op##sz, _mm_maskz_##op##_round_sh(x->m, As, Bs, 10), UP(M(0) ? r_##R(x->a[0], x->b[0], 2) : 0)) KERN(op##y, _mm256_##op##_ph(_mm256_loadu_ph(x->a), _mm256_loadu_ph(x->b)), EACH(16) o->h[k] = r_##R(a_, b_, x->rc))
BIN(add, add) BIN(sub, sub) BIN(mul, mul) BIN(div, div)
KERN(sqrt, _mm512_sqrt_ph(A), EACH(32) o->h[k] = r_sqrt(a_, x->rc)) KERN(sqrtr0, _mm512_sqrt_round_ph(A, 8), EACH(32) o->h[k] = r_sqrt(a_, 0)) KERN(sqrtr1, _mm512_sqrt_round_ph(A, 9), EACH(32) o->h[k] = r_sqrt(a_, 1)) KERN(sqrtr2, _mm512_mask_sqrt_round_ph(C, x->m, A, 10), EACH(32) o->h[k] = M(k) ? r_sqrt(a_, 2) : c_) KERN(sqrtr3, _mm512_sqrt_round_ph(A, 11), EACH(32) o->h[k] = r_sqrt(a_, 3))
KERN(sqrts, _mm_sqrt_sh(Bs, As), (memcpy(o->h, x->b, 16), o->h[0] = r_sqrt(x->a[0], x->rc))) KERN(sqrts2, _mm_sqrt_round_sh(Bs, As, 10), (memcpy(o->h, x->b, 16), o->h[0] = r_sqrt(x->a[0], 2)))
KERN(min, _mm512_min_ph(A, B), EACH(32) o->h[k] = r_min(a_, b_, 0)) KERN(max, _mm512_max_ph(A, B), EACH(32) o->h[k] = r_min(a_, b_, 1)) KERN(minm, _mm512_mask_min_ph(C, x->m, A, B), EACH(32) o->h[k] = M(k) ? r_min(a_, b_, 0) : c_) KERN(maxs, _mm_max_sh(As, Bs), UP(r_min(x->a[0], x->b[0], 1))) KERN(minx, _mm_min_ph(As, Bs), EACH(8) o->h[k] = r_min(a_, b_, 0))
/* fused */
#define FM(op, np, nc) \
  KERN(op, _mm512_##op##_ph(A, B, C), EACH(32) o->h[k] = r_fma(a_, b_, c_, np, nc, x->rc)) KERN(op##0, _mm512_##op##_round_ph(A, B, C, 8), EACH(32) o->h[k] = r_fma(a_, b_, c_, np, nc, 0)) \
  KERN(op##1, _mm512_mask_##op##_round_ph(A, x->m, B, C, 9), EACH(32) o->h[k] = M(k) ? r_fma(a_, b_, c_, np, nc, 1) : a_) KERN(op##2, _mm512_mask3_##op##_round_ph(A, B, C, x->m, 10), EACH(32) o->h[k] = M(k) ? r_fma(a_, b_, c_, np, nc, 2) : c_) \
  KERN(op##3, _mm512_maskz_##op##_round_ph(x->m, A, B, C, 11), EACH(32) o->h[k] = M(k) ? r_fma(a_, b_, c_, np, nc, 3) : 0) KERN(op##s, _mm_##op##_sh(As, Bs, Cs), UP(r_fma(x->a[0], x->b[0], x->c[0], np, nc, x->rc))) \
  KERN(op##s2, _mm_mask_##op##_round_sh(As, x->m, Bs, Cs, 10), UP(M(0) ? r_fma(x->a[0], x->b[0], x->c[0], np, nc, 2) : x->a[0])) KERN(op##s3, _mm_mask3_##op##_round_sh(As, Bs, Cs, x->m, 11), (memcpy(o->h, x->c, 16), o->h[0] = M(0) ? r_fma(x->a[0], x->b[0], x->c[0], np, nc, 3) : x->c[0]))
FM(fmadd, 0, 0) FM(fmsub, 0, 1) FM(fnmadd, 1, 0) FM(fnmsub, 1, 1)
KERN(addsub, _mm512_fmaddsub_ph(A, B, C), EACH(32) o->h[k] = r_fma(a_, b_, c_, 0, !(k & 1), x->rc)) KERN(addsub1, _mm512_fmaddsub_round_ph(A, B, C, 9), EACH(32) o->h[k] = r_fma(a_, b_, c_, 0, !(k & 1), 1)) KERN(subadd2, _mm512_fmsubadd_round_ph(A, B, C, 10), EACH(32) o->h[k] = r_fma(a_, b_, c_, 0, k & 1, 2)) KERN(subaddx, _mm_fmsubadd_ph(As, Bs, Cs), EACH(8) o->h[k] = r_fma(a_, b_, c_, 0, k & 1, x->rc))
/* complex */
#define CX(nm, e, conj, add, rcv, keep, all, n) KERN(nm, e, EACH(n) { if (all || M(k)) r_cplx(x->a + 2 * k, x->b + 2 * k, x->c + 2 * k, conj, add, rcv, o->h + 2 * k); else { o->h[2 * k] = keep[2 * k]; o->h[2 * k + 1] = keep[2 * k + 1]; } })
static const u16 Z[32];
CX(fmul, _mm512_fmul_pch(A, B), 0, 0, x->rc, Z, 1, 16) CX(fcmul, _mm512_fcmul_pch(A, B), 1, 0, x->rc, Z, 1, 16) CX(fmul1, _mm512_mask_fmul_round_pch(C, x->m, A, B, 9), 0, 0, 1, x->c, 0, 16) CX(fcmul2, _mm512_maskz_fcmul_round_pch(x->m, A, B, 10), 1, 0, 2, Z, 0, 16)
CX(fmaddc, _mm512_fmadd_pch(A, B, C), 0, 1, x->rc, Z, 1, 16) CX(fcmaddc, _mm512_fcmadd_pch(A, B, C), 1, 1, x->rc, Z, 1, 16) CX(fmaddc3, _mm512_mask_fmadd_round_pch(A, x->m, B, C, 11), 0, 1, 3, x->a, 0, 16) CX(fcmaddc0, _mm512_mask3_fcmadd_round_pch(A, B, C, x->m, 8), 1, 1, 0, x->c, 0, 16) CX(fmaddcz, _mm512_maskz_fmadd_pch(x->m, A, B, C), 0, 1, x->rc, Z, 0, 16) CX(fmulx, _mm_fmul_pch(As, Bs), 0, 0, x->rc, Z, 1, 4)
KERN(fmulsc, _mm_fmul_sch(As, Bs), (memcpy(o->h, x->a, 16), r_cplx(x->a, x->b, x->c, 0, 0, x->rc, o->h))) KERN(fcmaddsc, _mm_fcmadd_round_sch(As, Bs, Cs, 9), (memcpy(o->h, x->a, 16), r_cplx(x->a, x->b, x->c, 1, 1, 1, o->h))) KERN(fmaddscm, _mm_mask_fmadd_sch(As, x->m, Bs, Cs), (memcpy(o->h, x->a, 16), M(0) ? r_cplx(x->a, x->b, x->c, 0, 1, x->rc, o->h) : (void)0)) KERN(fmaddsc3, _mm_mask3_fmadd_sch(As, Bs, Cs, x->m), (memcpy(o->h, x->c, 16), M(0) ? r_cplx(x->a, x->b, x->c, 0, 1, x->rc, o->h) : (void)0)) KERN(fcmulscz, _mm_maskz_fcmul_sch(x->m, As, Bs), (memcpy(o->h, x->a, 16), M(0) ? r_cplx(x->a, x->b, x->c, 1, 0, x->rc, o->h) : (void)(o->h[0] = o->h[1] = 0)))
KERN(conj, _mm512_conj_pch(A), EACH(32) o->h[k] = a_ ^ (k & 1 ? 0x8000 : 0))
/* bits: the value must keep every bit, signalling NaNs too */
#define SI _mm512_castph_si512
#define PH _mm512_castsi512_ph
KERN(abs, _mm512_abs_ph(A), EACH(32) o->h[k] = a_ & 0x7fff) KERN(neg, PH(_mm512_xor_si512(SI(A), _mm512_set1_epi16(-32768))), EACH(32) o->h[k] = a_ ^ 0x8000) KERN(nabs, PH(_mm512_or_si512(SI(A), _mm512_set1_epi16(-32768))), EACH(32) o->h[k] = a_ | 0x8000)
KERN(cpsgn, PH(_mm512_ternarylogic_epi32(SI(A), SI(B), _mm512_set1_epi16(0x7fff), 0xE4)), EACH(32) o->h[k] = (a_ & 0x7fff) | (b_ & 0x8000)) KERN(blend, _mm512_mask_blend_ph(x->m, A, B), EACH(32) o->h[k] = M(k) ? b_ : a_) KERN(minabs, _mm512_min_ph(_mm512_abs_ph(A), _mm512_abs_ph(B)), EACH(32) o->h[k] = r_min(a_ & 0x7fff, b_ & 0x7fff, 0))
KERN(perm, _mm512_permutex2var_ph(A, I, B), EACH(32) { int j = x->i.w[k] & 63; o->h[k] = j & 32 ? x->b[j & 31] : x->a[j]; }) KERN(movesh, _mm_mask_move_sh(Cs, x->m, As, Bs), UP(M(0) ? x->b[0] : x->c[0])) KERN(set1, _mm512_set1_ph(_mm_cvtsh_h(As)), EACH(32) o->h[k] = x->a[0]) KERN(cvtsi, _mm_cvtsi128_si16(_mm_castph_si128(As)), o->h[0] = x->a[0])
KERN(isz, (int)_mm512_cmpeq_epi16_mask(_mm512_and_si512(SI(A), _mm512_set1_epi16(0x7fff)), _mm512_setzero_si512()), { u32 v = 0; EACH(32) v |= (u32)r_zero(a_) << k; o->d[0] = v; }) KERN(expz, (int)_mm512_testn_epi16_mask(SI(A), _mm512_set1_epi16(0x7c00)), { u32 v = 0; EACH(32) v |= (u32) !(a_ & 0x7c00) << k; o->d[0] = v; }) KERN(isnani, (int)_mm512_cmpgt_epi16_mask(_mm512_and_si512(SI(A), _mm512_set1_epi16(0x7fff)), _mm512_set1_epi16(0x7c00)), { u32 v = 0; EACH(32) v |= (u32)r_nan(a_) << k; o->d[0] = v; })
/* classification of a value and of its magnitude */
#define FC(k1) KERN(fc##k1, (int)_mm512_fpclass_ph_mask(A, k1), { u32 v = 0; EACH(32) v |= (u32)r_class(a_, k1) << k; o->d[0] = v; }) KERN(fca##k1, (int)_mm512_fpclass_ph_mask(_mm512_abs_ph(A), k1), { u32 v = 0; EACH(32) v |= (u32)r_class(a_ & 0x7fff, k1) << k; o->d[0] = v; }) KERN(fcs##k1, (int)_mm_fpclass_sh_mask(As, k1), o->d[0] = r_class(x->a[0], k1))
FC(1) FC(2) FC(4) FC(8) FC(16) FC(32) FC(64) FC(128) FC(129) FC(6) FC(24) FC(38) FC(103) FC(255)
/* compares */
#define CM(p) KERN(cm##p, (int)_mm512_cmp_ph_mask(A, B, p), { u32 v = 0; EACH(32) v |= (u32)r_cmp(a_, b_, p) << k; o->d[0] = v; }) KERN(cs##p, (int)_mm_cmp_sh_mask(As, Bs, p), o->d[0] = r_cmp(x->a[0], x->b[0], p))
CM(0) CM(1) CM(2) CM(3) CM(4) CM(5) CM(6) CM(7) CM(8) CM(9) CM(10) CM(12) CM(13) CM(14) CM(17) CM(28)
KERN(comlt, _mm_comilt_sh(As, Bs), o->d[0] = r_cmp(x->a[0], x->b[0], 1)) KERN(comeq, _mm_ucomieq_sh(As, Bs), o->d[0] = r_cmp(x->a[0], x->b[0], 0)) KERN(comneq, _mm_comineq_sh(As, Bs), o->d[0] = r_cmp(x->a[0], x->b[0], 4)) KERN(comge, _mm_ucomige_sh(As, Bs), o->d[0] = r_cmp(x->a[0], x->b[0], 13))
/* to integers */
#define LO(v, n) _mm512_cast##n(v)
#define Ah _mm256_loadu_ph(x->a)
#define TI(nm, arg, n, w, u, fld) KERN(nm, _mm512_cvt##nm(arg), EACH(n) o->fld[k] = r_toint(a_, w, u, x->rc)) KERN(nm##_1, _mm512_cvt_round##nm(arg, 9), EACH(n) o->fld[k] = r_toint(a_, w, u, 1)) KERN(nm##_2, _mm512_cvt_round##nm(arg, 10), EACH(n) o->fld[k] = r_toint(a_, w, u, 2)) KERN(nm##_0, _mm512_cvt_round##nm(arg, 8), EACH(n) o->fld[k] = r_toint(a_, w, u, 0)) KERN(t##nm, _mm512_cvtt##nm(arg), EACH(n) o->fld[k] = r_toint(a_, w, u, 3))
TI(ph_epi16, A, 32, 16, 0, h) TI(ph_epu16, A, 32, 16, 1, h) TI(ph_epi32, Ah, 16, 32, 0, d) TI(ph_epu32, Ah, 16, 32, 1, d) TI(ph_epi64, As, 8, 64, 0, q) TI(ph_epu64, As, 8, 64, 1, q)
KERN(shi32, _mm_cvtsh_i32(As), o->d[0] = r_toint(x->a[0], 32, 0, x->rc)) KERN(shu32, _mm_cvt_roundsh_u32(As, 10), o->d[0] = r_toint(x->a[0], 32, 1, 2)) KERN(shi64, _mm_cvt_roundsh_i64(As, 9), o->q[0] = r_toint(x->a[0], 64, 0, 1)) KERN(shu64, _mm_cvttsh_u64(As), o->q[0] = r_toint(x->a[0], 64, 1, 3))
/* from integers */
#define FI(nm, n, fld, ty, F) KERN(nm, _mm512_cvt##nm(I), EACH(n) o->h[k] = F((ty)x->i.fld[k], x->rc)) KERN(nm##_0, _mm512_cvt_round##nm(I, 8), EACH(n) o->h[k] = F((ty)x->i.fld[k], 0)) KERN(nm##_1, _mm512_cvt_round##nm(I, 9), EACH(n) o->h[k] = F((ty)x->i.fld[k], 1)) KERN(nm##_2, _mm512_cvt_round##nm(I, 10), EACH(n) o->h[k] = F((ty)x->i.fld[k], 2)) KERN(nm##_3, _mm512_cvt_round##nm(I, 11), EACH(n) o->h[k] = F((ty)x->i.fld[k], 3))
#define FU(v, rc) r_fromu(0, v, rc)
FI(epi16_ph, 32, w, int16_t, r_fromi) FI(epu16_ph, 32, w, u16, FU) FI(epi32_ph, 16, d, int32_t, r_fromi) FI(epu32_ph, 16, d, u32, FU) FI(epi64_ph, 8, q, i64, r_fromi) FI(epu64_ph, 8, q, u64, FU)
KERN(i64sh, _mm_cvt_roundi64_sh(As, x->i.q[0], 9), UP(r_fromi(x->i.q[0], 1))) KERN(u64sh, _mm_cvtu64_sh(As, x->i.q[0]), UP(FU(x->i.q[0], x->rc))) KERN(i32sh, _mm_cvti32_sh(As, x->i.d[0]), UP(r_fromi((int)x->i.d[0], x->rc))) KERN(qq2phx, _mm_cvtepi64_ph(_mm_loadu_si128((void *)x->i.q)), EACH(2) o->h[k] = r_fromi(x->i.q[k], x->rc))
/* float and double */
#define D _mm512_loadu_pd(x->i.q)
#define S _mm512_loadu_ps(x->i.q)
KERN(pd_ph, _mm512_cvtpd_ph(D), EACH(8) o->h[k] = r_fromd(x->i.q[k], x->daz, x->rc)) KERN(pd_ph0, _mm512_cvt_roundpd_ph(D, 8), EACH(8) o->h[k] = r_fromd(x->i.q[k], x->daz, 0)) KERN(pd_ph1, _mm512_cvt_roundpd_ph(D, 9), EACH(8) o->h[k] = r_fromd(x->i.q[k], x->daz, 1)) KERN(pd_ph2, _mm512_cvt_roundpd_ph(D, 10), EACH(8) o->h[k] = r_fromd(x->i.q[k], x->daz, 2)) KERN(sd_sh3, _mm_cvt_roundsd_sh(As, _mm_loadu_pd((double *)x->i.q), 11), UP(r_fromd(x->i.q[0], x->daz, 3))) KERN(sd_sh, _mm_cvtsd_sh(As, _mm_loadu_pd((double *)x->i.q)), UP(r_fromd(x->i.q[0], x->daz, x->rc)))
KERN(ps_ph, _mm512_cvtxps_ph(S), EACH(16) o->h[k] = r_froms(x->i.d[k], x->daz, x->rc)) KERN(ps_ph1, _mm512_cvtx_roundps_ph(S, 9), EACH(16) o->h[k] = r_froms(x->i.d[k], x->daz, 1)) KERN(ss_sh2, _mm_cvt_roundss_sh(As, _mm_loadu_ps((float *)x->i.q), 10), UP(r_froms(x->i.d[0], x->daz, 2)))
static u64 dbl(u16 h) { u32 f = r_tof(h); float y; memcpy(&y, &f, 4); if (r_nan(h)) return (u64)(h & 0x8000) << 48 | 0x7ff8000000000000ull | (u64)(h & 0x3ff) << 42; double d = y; u64 q; memcpy(&q, &d, 8); return q; }
KERN(ph_ps, _mm512_cvtxph_ps(Ah), EACH(16) o->d[k] = r_tof(a_)) KERN(ph_pd, _mm512_cvtph_pd(As), EACH(8) o->q[k] = dbl(a_)) KERN(sh_ss, _mm_cvtsh_ss(_mm_setzero_ps(), As), o->d[0] = r_tof(x->a[0])) KERN(sh_sd, _mm_cvtsh_sd(_mm_setzero_pd(), As), o->q[0] = dbl(x->a[0]))
/* plain C on _Float16, default environment */
#define LP(nm, e, body) NI void f_##nm(const In *x, Out *o) { const _Float16 *restrict a = (const _Float16 *)x->a, *restrict b = (const _Float16 *)x->b, *restrict c = (const _Float16 *)x->c; _Float16 *restrict d = (_Float16 *)o->h; (void)b; (void)c; for (int k = 0; k < 32; k++) d[k] = e; } static void w_##nm(const In *x, Out *o) { EACH(32) o->h[k] = body; }
LP(cadd, a[k] + b[k], r_add(a_, b_, 0)) LP(cmul, a[k] * b[k], r_mul(a_, b_, 0)) LP(cdiv, a[k] / b[k], r_div(a_, b_, 0)) LP(csqrt, __builtin_sqrtf16(a[k]), r_sqrt(a_, 0)) LP(cfma, __builtin_fmaf16(a[k], b[k], c[k]), r_fma(a_, b_, c_, 0, 0, 0)) LP(cmad, a[k] * b[k] + c[k], r_fma(a_, b_, c_, 0, 0, 0)) LP(cmsub, c[k] - a[k] * b[k], r_fma(a_, b_, c_, 1, 0, 0))
LP(cneg, -a[k], a_ ^ 0x8000) LP(cabs, __builtin_fabsf16(a[k]), a_ & 0x7fff) LP(ccps, __builtin_copysignf16(a[k], b[k]), (a_ & 0x7fff) | (b_ & 0x8000)) LP(csel, a[k] < b[k] ? a[k] : b[k], r_cmp(a_, b_, 1) ? a_ : b_) LP(cdbl, ({ double t; memcpy(&t, &x->i.q[k & 7], 8); (_Float16)t; }), r_fromd(x->i.q[k & 7], 0, 0)) LP(cint, (_Float16)(i64)x->i.q[k & 7], r_fromi(x->i.q[k & 7], 0)) LP(cflt, ({ float t; memcpy(&t, &x->i.d[k & 15], 4); (_Float16)t; }), r_froms(x->i.d[k & 15], 0, 0))
LP(cbit, ({ u16 v; memcpy(&v, &a[k], 2); v &= 0x7fff; _Float16 t; memcpy(&t, &v, 2); t; }), a_ & 0x7fff)
#include "fp16_self_tab.h"
static u64 s = 88172645463325252ull; static u64 rnd(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
static const u16 SP[] = {0, 1, 2, 0x3ff, 0x400, 0x401, 0x3c00, 0x3c01, 0x3bff, 0x7bff, 0x7bfe, 0x7c00, 0x7e00, 0x7c01, 0x7d55, 0x7fff, 0x4000, 0x1000, 0x1400, 0x0c00, 0x3800, 0x6400, 0x6bff, 0x43ff, 0x57ff};
static u16 gen(int cls) { u16 r = rnd(); switch (cls) { case 0: return r; case 1: return SP[rnd() % 25] | (r & 0x8000); case 2: return (r & 0x83ff) | (rnd() % 8 + 10) << 10; case 3: return r & 0x83ff; default: return (r & 0x8fff) | 0x6000 >> (rnd() & 1); } }
static const u64 IV[] = {65519, 65520, 65521, 65504, 65535, 65536, 2047, 2048, 2049, 4097, 4098, 4099, 8194, 8197, 32775, 65503, 131072, 1ull << 31, 1ull << 32, 1ull << 53, (1ull << 53) + 1, ~0ull, 1ull << 63, 33554433};
static u64 geni(void) { switch (rnd() % 5) { case 0: return rnd(); case 1: { u64 v = IV[rnd() % 24]; return rnd() & 1 ? -v : v; } case 2: { u64 v = rnd() >> (rnd() & 63); return rnd() & 1 ? -v : v; } case 3: { /* doubles around half values and midpoints */ u16 h = rnd(); if ((h & 0x7c00) == 0x7c00) h &= 0xbfff; double t = (double)r_fix(h) * 0x1p-24; u64 q; if (rnd() & 1) t += (rnd() & 1 ? 0.5 : -0.5) * 0x1p-24 * (1 << ((h >> 10 & 31) ? (h >> 10 & 31) - 1 : 0)); memcpy(&q, &t, 8); return q + (rnd() % 5) - 2; } default: { u32 v[2]; for (int j = 0; j < 2; j++) { u16 h = rnd(); if ((h & 0x7c00) == 0x7c00) h &= 0xbfff; v[j] = r_tof(h) + (rnd() & 1 ? 0x1000 : 0) + (rnd() % 3) - 1; } return v[0] | (u64)v[1] << 32; } } }
int main(int argc, char **argv) {
  long it = argc > 1 ? atol(argv[1]) : 2000, bad = 0, n = 0; int fast = argc > 2 ? atoi(argv[2]) : 0; const char *only = argc > 3 ? argv[3] : 0;
  static int seen[NK]; int kb = 0;
  for (long i = 0; i < it; i++) {
    In x; Out g, w; int exh = i < 2048 * 4; int cls = rnd() % 6;
    for (int k = 0; k < 32; k++) { x.a[k] = exh ? (u16)((i & 2047) * 32 + k) : gen(cls > 4 ? rnd() % 5 : cls); x.b[k] = gen(rnd() % 5); x.c[k] = gen(rnd() % 5); if (cls == 2 && !exh && (rnd() & 1)) { x.c[k] = r_mul(x.a[k], x.b[k], 0) ^ 0x8000; x.c[k] ^= rnd() % 3; } }
    for (int k = 0; k < 8; k++) x.i.q[k] = geni();
    x.m = rnd(); x.rc = i >> 11 & 3; x.daz = 0; unsigned csr = 0x1f80 | x.rc << 13; if (!exh || (i & 1)) { int z = rnd() & 3; if (z & 1) csr |= 0x40, x.daz = 1; if (z & 2) csr |= 0x8000; }
    for (int t = 0; t < NK; t++) {
      const K *q = &T[t]; if (only && strcmp(only, q->n)) continue; if (exh && !q->un && (i & 7)) continue; if (i >= 2048 * 8 && q->un) continue;
      In y = x; if ((q->fl & 4) && (y.rc || csr != 0x1f80)) continue; if (fast && (q->fl & 6)) continue;
      if (q->fl & 8) for (int k = 0; k < 32; k++) { int p = k ^ 1; int c = r_nan(y.a[k]) + r_nan(y.b[k]) + r_nan(y.c[k]); if (q->fl & 16) c += r_nan(y.a[p]) + r_nan(y.b[p]) + r_nan(y.c[p]); if (c > 1) { y.b[k] &= 0xbfff; y.c[k] &= 0xbfff; if (q->fl & 16) { y.a[p] &= 0xbfff; y.b[p] &= 0xbfff; y.c[p] &= 0xbfff; } } }
      if (q->fl & 32) for (int k = 0; k < 32; k++) if (r_nan(y.a[k])) y.a[k] |= 0x200; /* plain C: signalling NaNs left out */
      memset(&g, 0, sizeof g); memset(&w, 0, sizeof w); q->r(&y, &w);
      _mm_setcsr(csr); q->f(&y, &g); unsigned now = _mm_getcsr(); _mm_setcsr(0x1f80); n++;
      int nanok = 0; if ((q->fl & 4) && memcmp(&g, &w, 64)) { nanok = 1; for (int k = 0; k < 32; k++) if (g.h[k] != w.h[k] && !(r_nan(g.h[k]) && r_nan(w.h[k]))) nanok = 0; }
      if ((memcmp(&g, &w, 64) && !nanok) || ((now ^ csr) & ~63u)) { bad++; if (!seen[t]++) { kb++; for (int k = 0; k < 32; k++) if (g.h[k] != w.h[k]) { printf("BAD %s csr %x word %d: a %04x b %04x c %04x i %llx mask %d got %04x want %04x\n", q->n, csr, k, y.a[k], y.b[k], y.c[k], (unsigned long long)y.i.q[k & 7], y.m >> k & 1, g.h[k], w.h[k]); break; } if ((now ^ csr) & ~63u) printf("BAD %s MXCSR\n", q->n); } }
    }
  }
  printf("x16: %ld calls, %ld wrong in %d of %d kernels\n", n, bad, kb, NK); return bad != 0;
}
