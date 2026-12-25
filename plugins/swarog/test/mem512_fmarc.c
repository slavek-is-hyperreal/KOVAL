// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B mem512: the AVX-512 fused multiply-add forms with embedded rounding, every rounding
// under every MXCSR mode (DAZ and FTZ apply, the rounding control does not); the control bits of
// MXCSR afterwards are part of the result. -DFMA_ASM_ORACLE: the fixed 231 instructions with the
// same rounding (which NaN wins depends on the operand roles of the instruction, and clang is free
// to choose another form for an intrinsic).
#include "float512_common.h"
#ifndef ITERS
#define ITERS 60
#endif

#define M16 (__mmask16)m
#define M8 (__mmask8)m
#define PS(p) IN(__m512, p)
#define PD(p) IN(__m512d, p)
#define SS(p) IN(__m128, p)
#define SD(p) IN(__m128d, p)
#ifdef FMA_ASM_ORACLE
#define UN(T, fn, insn, R, ER, A, B, C) \
  ({ T x_ = A, y_ = B, r_ = C; __asm__(insn " " ER ", %2, %1, %0" : "+v"(r_) : "v"(x_), "v"(y_)); r_; })
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_8, __m512, UN(__m512, , "vfmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmadd_ps_8, __m512, _mm512_fmadd_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask_8, __m512, _mm512_mask_fmadd_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_maskz_8, __m512, _mm512_maskz_fmadd_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask3_8, __m512, _mm512_mask3_fmadd_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_8, __m512d, UN(__m512d, , "vfmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmadd_pd_8, __m512d, _mm512_fmadd_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask_8, __m512d, _mm512_mask_fmadd_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_maskz_8, __m512d, _mm512_maskz_fmadd_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask3_8, __m512d, _mm512_mask3_fmadd_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_8, __m512, UN(__m512, , "vfmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsub_ps_8, __m512, _mm512_fmsub_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask_8, __m512, _mm512_mask_fmsub_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_maskz_8, __m512, _mm512_maskz_fmsub_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask3_8, __m512, _mm512_mask3_fmsub_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_8, __m512d, UN(__m512d, , "vfmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsub_pd_8, __m512d, _mm512_fmsub_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask_8, __m512d, _mm512_mask_fmsub_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_maskz_8, __m512d, _mm512_maskz_fmsub_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask3_8, __m512d, _mm512_mask3_fmsub_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_8, __m512, UN(__m512, , "vfnmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmadd_ps_8, __m512, _mm512_fnmadd_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask_8, __m512, _mm512_mask_fnmadd_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_maskz_8, __m512, _mm512_maskz_fnmadd_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask3_8, __m512, _mm512_mask3_fnmadd_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_8, __m512d, UN(__m512d, , "vfnmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmadd_pd_8, __m512d, _mm512_fnmadd_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask_8, __m512d, _mm512_mask_fnmadd_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_maskz_8, __m512d, _mm512_maskz_fnmadd_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask3_8, __m512d, _mm512_mask3_fnmadd_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_8, __m512, UN(__m512, , "vfnmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmsub_ps_8, __m512, _mm512_fnmsub_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask_8, __m512, _mm512_mask_fnmsub_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_maskz_8, __m512, _mm512_maskz_fnmsub_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask3_8, __m512, _mm512_mask3_fnmsub_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_8, __m512d, UN(__m512d, , "vfnmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmsub_pd_8, __m512d, _mm512_fnmsub_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask_8, __m512d, _mm512_mask_fnmsub_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_maskz_8, __m512d, _mm512_maskz_fnmsub_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask3_8, __m512d, _mm512_mask3_fnmsub_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_8, __m512, UN(__m512, , "vfmaddsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmaddsub_ps_8, __m512, _mm512_fmaddsub_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask_8, __m512, _mm512_mask_fmaddsub_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_maskz_8, __m512, _mm512_maskz_fmaddsub_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask3_8, __m512, _mm512_mask3_fmaddsub_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_8, __m512d, UN(__m512d, , "vfmaddsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmaddsub_pd_8, __m512d, _mm512_fmaddsub_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask_8, __m512d, _mm512_mask_fmaddsub_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_maskz_8, __m512d, _mm512_maskz_fmaddsub_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask3_8, __m512d, _mm512_mask3_fmaddsub_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_8, __m512, UN(__m512, , "vfmsubadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsubadd_ps_8, __m512, _mm512_fmsubadd_round_ps(PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask_8, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask_8, __m512, _mm512_mask_fmsubadd_round_ps(PS(a), M16, PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_maskz_8, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_maskz_8, __m512, _mm512_maskz_fmsubadd_round_ps(M16, PS(a), PS(b), PS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask3_8, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rn-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask3_8, __m512, _mm512_mask3_fmsubadd_round_ps(PS(a), PS(b), PS(c), M16, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_8, __m512d, UN(__m512d, , "vfmsubadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsubadd_pd_8, __m512d, _mm512_fmsubadd_round_pd(PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask_8, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask_8, __m512d, _mm512_mask_fmsubadd_round_pd(PD(a), M8, PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_maskz_8, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_maskz_8, __m512d, _mm512_maskz_fmsubadd_round_pd(M8, PD(a), PD(b), PD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask3_8, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rn-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask3_8, __m512d, _mm512_mask3_fmsubadd_round_pd(PD(a), PD(b), PD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask_8, __m128, _mm_mask_fmadd_round_ss(SS(a), M8, SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_maskz_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_maskz_8, __m128, _mm_maskz_fmadd_round_ss(M8, SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask3_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask3_8, __m128, _mm_mask3_fmadd_round_ss(SS(a), SS(b), SS(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_8, __m128, _mm_fmadd_round_ss(SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask_8, __m128d, _mm_mask_fmadd_round_sd(SD(a), M8, SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_maskz_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_maskz_8, __m128d, _mm_maskz_fmadd_round_sd(M8, SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask3_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask3_8, __m128d, _mm_mask3_fmadd_round_sd(SD(a), SD(b), SD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_8, __m128d, _mm_fmadd_round_sd(SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask_8, __m128, _mm_mask_fmsub_round_ss(SS(a), M8, SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_maskz_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_maskz_8, __m128, _mm_maskz_fmsub_round_ss(M8, SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask3_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask3_8, __m128, _mm_mask3_fmsub_round_ss(SS(a), SS(b), SS(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_8, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_8, __m128, _mm_fmsub_round_ss(SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask_8, __m128d, _mm_mask_fmsub_round_sd(SD(a), M8, SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_maskz_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_maskz_8, __m128d, _mm_maskz_fmsub_round_sd(M8, SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask3_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask3_8, __m128d, _mm_mask3_fmsub_round_sd(SD(a), SD(b), SD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_8, __m128d, _mm_fmsub_round_sd(SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask_8, __m128, _mm_mask_fnmadd_round_ss(SS(a), M8, SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_maskz_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_maskz_8, __m128, _mm_maskz_fnmadd_round_ss(M8, SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask3_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask3_8, __m128, _mm_mask3_fnmadd_round_ss(SS(a), SS(b), SS(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_8, __m128, _mm_fnmadd_round_ss(SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask_8, __m128d, _mm_mask_fnmadd_round_sd(SD(a), M8, SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_maskz_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_maskz_8, __m128d, _mm_maskz_fnmadd_round_sd(M8, SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask3_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask3_8, __m128d, _mm_mask3_fnmadd_round_sd(SD(a), SD(b), SD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_8, __m128d, _mm_fnmadd_round_sd(SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask_8, __m128, _mm_mask_fnmsub_round_ss(SS(a), M8, SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_maskz_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_maskz_8, __m128, _mm_maskz_fnmsub_round_ss(M8, SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask3_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask3_8, __m128, _mm_mask3_fnmsub_round_ss(SS(a), SS(b), SS(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_8, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rn-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_8, __m128, _mm_fnmsub_round_ss(SS(a), SS(b), SS(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask_8, __m128d, _mm_mask_fnmsub_round_sd(SD(a), M8, SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_maskz_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_maskz_8, __m128d, _mm_maskz_fnmsub_round_sd(M8, SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask3_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask3_8, __m128d, _mm_mask3_fnmsub_round_sd(SD(a), SD(b), SD(c), M8, 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_8, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rn-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_8, __m128d, _mm_fnmsub_round_sd(SD(a), SD(b), SD(c), 8))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_9, __m512, UN(__m512, , "vfmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmadd_ps_9, __m512, _mm512_fmadd_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask_9, __m512, _mm512_mask_fmadd_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_maskz_9, __m512, _mm512_maskz_fmadd_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask3_9, __m512, _mm512_mask3_fmadd_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_9, __m512d, UN(__m512d, , "vfmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmadd_pd_9, __m512d, _mm512_fmadd_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask_9, __m512d, _mm512_mask_fmadd_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_maskz_9, __m512d, _mm512_maskz_fmadd_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask3_9, __m512d, _mm512_mask3_fmadd_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_9, __m512, UN(__m512, , "vfmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsub_ps_9, __m512, _mm512_fmsub_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask_9, __m512, _mm512_mask_fmsub_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_maskz_9, __m512, _mm512_maskz_fmsub_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask3_9, __m512, _mm512_mask3_fmsub_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_9, __m512d, UN(__m512d, , "vfmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsub_pd_9, __m512d, _mm512_fmsub_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask_9, __m512d, _mm512_mask_fmsub_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_maskz_9, __m512d, _mm512_maskz_fmsub_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask3_9, __m512d, _mm512_mask3_fmsub_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_9, __m512, UN(__m512, , "vfnmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmadd_ps_9, __m512, _mm512_fnmadd_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask_9, __m512, _mm512_mask_fnmadd_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_maskz_9, __m512, _mm512_maskz_fnmadd_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask3_9, __m512, _mm512_mask3_fnmadd_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_9, __m512d, UN(__m512d, , "vfnmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmadd_pd_9, __m512d, _mm512_fnmadd_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask_9, __m512d, _mm512_mask_fnmadd_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_maskz_9, __m512d, _mm512_maskz_fnmadd_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask3_9, __m512d, _mm512_mask3_fnmadd_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_9, __m512, UN(__m512, , "vfnmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmsub_ps_9, __m512, _mm512_fnmsub_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask_9, __m512, _mm512_mask_fnmsub_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_maskz_9, __m512, _mm512_maskz_fnmsub_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask3_9, __m512, _mm512_mask3_fnmsub_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_9, __m512d, UN(__m512d, , "vfnmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmsub_pd_9, __m512d, _mm512_fnmsub_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask_9, __m512d, _mm512_mask_fnmsub_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_maskz_9, __m512d, _mm512_maskz_fnmsub_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask3_9, __m512d, _mm512_mask3_fnmsub_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_9, __m512, UN(__m512, , "vfmaddsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmaddsub_ps_9, __m512, _mm512_fmaddsub_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask_9, __m512, _mm512_mask_fmaddsub_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_maskz_9, __m512, _mm512_maskz_fmaddsub_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask3_9, __m512, _mm512_mask3_fmaddsub_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_9, __m512d, UN(__m512d, , "vfmaddsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmaddsub_pd_9, __m512d, _mm512_fmaddsub_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask_9, __m512d, _mm512_mask_fmaddsub_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_maskz_9, __m512d, _mm512_maskz_fmaddsub_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask3_9, __m512d, _mm512_mask3_fmaddsub_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_9, __m512, UN(__m512, , "vfmsubadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsubadd_ps_9, __m512, _mm512_fmsubadd_round_ps(PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask_9, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask_9, __m512, _mm512_mask_fmsubadd_round_ps(PS(a), M16, PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_maskz_9, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_maskz_9, __m512, _mm512_maskz_fmsubadd_round_ps(M16, PS(a), PS(b), PS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask3_9, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rd-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask3_9, __m512, _mm512_mask3_fmsubadd_round_ps(PS(a), PS(b), PS(c), M16, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_9, __m512d, UN(__m512d, , "vfmsubadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsubadd_pd_9, __m512d, _mm512_fmsubadd_round_pd(PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask_9, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask_9, __m512d, _mm512_mask_fmsubadd_round_pd(PD(a), M8, PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_maskz_9, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_maskz_9, __m512d, _mm512_maskz_fmsubadd_round_pd(M8, PD(a), PD(b), PD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask3_9, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rd-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask3_9, __m512d, _mm512_mask3_fmsubadd_round_pd(PD(a), PD(b), PD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask_9, __m128, _mm_mask_fmadd_round_ss(SS(a), M8, SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_maskz_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_maskz_9, __m128, _mm_maskz_fmadd_round_ss(M8, SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask3_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask3_9, __m128, _mm_mask3_fmadd_round_ss(SS(a), SS(b), SS(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_9, __m128, _mm_fmadd_round_ss(SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask_9, __m128d, _mm_mask_fmadd_round_sd(SD(a), M8, SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_maskz_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_maskz_9, __m128d, _mm_maskz_fmadd_round_sd(M8, SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask3_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask3_9, __m128d, _mm_mask3_fmadd_round_sd(SD(a), SD(b), SD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_9, __m128d, _mm_fmadd_round_sd(SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask_9, __m128, _mm_mask_fmsub_round_ss(SS(a), M8, SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_maskz_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_maskz_9, __m128, _mm_maskz_fmsub_round_ss(M8, SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask3_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask3_9, __m128, _mm_mask3_fmsub_round_ss(SS(a), SS(b), SS(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_9, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_9, __m128, _mm_fmsub_round_ss(SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask_9, __m128d, _mm_mask_fmsub_round_sd(SD(a), M8, SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_maskz_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_maskz_9, __m128d, _mm_maskz_fmsub_round_sd(M8, SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask3_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask3_9, __m128d, _mm_mask3_fmsub_round_sd(SD(a), SD(b), SD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_9, __m128d, _mm_fmsub_round_sd(SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask_9, __m128, _mm_mask_fnmadd_round_ss(SS(a), M8, SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_maskz_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_maskz_9, __m128, _mm_maskz_fnmadd_round_ss(M8, SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask3_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask3_9, __m128, _mm_mask3_fnmadd_round_ss(SS(a), SS(b), SS(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_9, __m128, _mm_fnmadd_round_ss(SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask_9, __m128d, _mm_mask_fnmadd_round_sd(SD(a), M8, SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_maskz_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_maskz_9, __m128d, _mm_maskz_fnmadd_round_sd(M8, SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask3_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask3_9, __m128d, _mm_mask3_fnmadd_round_sd(SD(a), SD(b), SD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_9, __m128d, _mm_fnmadd_round_sd(SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask_9, __m128, _mm_mask_fnmsub_round_ss(SS(a), M8, SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_maskz_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_maskz_9, __m128, _mm_maskz_fnmsub_round_ss(M8, SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask3_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask3_9, __m128, _mm_mask3_fnmsub_round_ss(SS(a), SS(b), SS(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_9, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rd-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_9, __m128, _mm_fnmsub_round_ss(SS(a), SS(b), SS(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask_9, __m128d, _mm_mask_fnmsub_round_sd(SD(a), M8, SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_maskz_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_maskz_9, __m128d, _mm_maskz_fnmsub_round_sd(M8, SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask3_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask3_9, __m128d, _mm_mask3_fnmsub_round_sd(SD(a), SD(b), SD(c), M8, 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_9, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rd-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_9, __m128d, _mm_fnmsub_round_sd(SD(a), SD(b), SD(c), 9))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_10, __m512, UN(__m512, , "vfmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmadd_ps_10, __m512, _mm512_fmadd_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask_10, __m512, _mm512_mask_fmadd_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_maskz_10, __m512, _mm512_maskz_fmadd_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask3_10, __m512, _mm512_mask3_fmadd_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_10, __m512d, UN(__m512d, , "vfmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmadd_pd_10, __m512d, _mm512_fmadd_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask_10, __m512d, _mm512_mask_fmadd_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_maskz_10, __m512d, _mm512_maskz_fmadd_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask3_10, __m512d, _mm512_mask3_fmadd_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_10, __m512, UN(__m512, , "vfmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsub_ps_10, __m512, _mm512_fmsub_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask_10, __m512, _mm512_mask_fmsub_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_maskz_10, __m512, _mm512_maskz_fmsub_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask3_10, __m512, _mm512_mask3_fmsub_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_10, __m512d, UN(__m512d, , "vfmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsub_pd_10, __m512d, _mm512_fmsub_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask_10, __m512d, _mm512_mask_fmsub_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_maskz_10, __m512d, _mm512_maskz_fmsub_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask3_10, __m512d, _mm512_mask3_fmsub_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_10, __m512, UN(__m512, , "vfnmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmadd_ps_10, __m512, _mm512_fnmadd_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask_10, __m512, _mm512_mask_fnmadd_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_maskz_10, __m512, _mm512_maskz_fnmadd_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask3_10, __m512, _mm512_mask3_fnmadd_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_10, __m512d, UN(__m512d, , "vfnmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmadd_pd_10, __m512d, _mm512_fnmadd_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask_10, __m512d, _mm512_mask_fnmadd_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_maskz_10, __m512d, _mm512_maskz_fnmadd_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask3_10, __m512d, _mm512_mask3_fnmadd_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_10, __m512, UN(__m512, , "vfnmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmsub_ps_10, __m512, _mm512_fnmsub_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask_10, __m512, _mm512_mask_fnmsub_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_maskz_10, __m512, _mm512_maskz_fnmsub_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask3_10, __m512, _mm512_mask3_fnmsub_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_10, __m512d, UN(__m512d, , "vfnmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmsub_pd_10, __m512d, _mm512_fnmsub_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask_10, __m512d, _mm512_mask_fnmsub_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_maskz_10, __m512d, _mm512_maskz_fnmsub_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask3_10, __m512d, _mm512_mask3_fnmsub_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_10, __m512, UN(__m512, , "vfmaddsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmaddsub_ps_10, __m512, _mm512_fmaddsub_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask_10, __m512, _mm512_mask_fmaddsub_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmaddsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_maskz_10, __m512, _mm512_maskz_fmaddsub_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask3_10, __m512, _mm512_mask3_fmaddsub_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_10, __m512d, UN(__m512d, , "vfmaddsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmaddsub_pd_10, __m512d, _mm512_fmaddsub_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask_10, __m512d, _mm512_mask_fmaddsub_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_maskz_10, __m512d, _mm512_maskz_fmaddsub_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask3_10, __m512d, _mm512_mask3_fmaddsub_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_10, __m512, UN(__m512, , "vfmsubadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsubadd_ps_10, __m512, _mm512_fmsubadd_round_ps(PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask_10, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask_10, __m512, _mm512_mask_fmsubadd_round_ps(PS(a), M16, PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_maskz_10, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsubadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_maskz_10, __m512, _mm512_maskz_fmsubadd_round_ps(M16, PS(a), PS(b), PS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask3_10, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{ru-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask3_10, __m512, _mm512_mask3_fmsubadd_round_ps(PS(a), PS(b), PS(c), M16, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_10, __m512d, UN(__m512d, , "vfmsubadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsubadd_pd_10, __m512d, _mm512_fmsubadd_round_pd(PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask_10, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask_10, __m512d, _mm512_mask_fmsubadd_round_pd(PD(a), M8, PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_maskz_10, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_maskz_10, __m512d, _mm512_maskz_fmsubadd_round_pd(M8, PD(a), PD(b), PD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask3_10, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{ru-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask3_10, __m512d, _mm512_mask3_fmsubadd_round_pd(PD(a), PD(b), PD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask_10, __m128, _mm_mask_fmadd_round_ss(SS(a), M8, SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_maskz_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_maskz_10, __m128, _mm_maskz_fmadd_round_ss(M8, SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask3_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask3_10, __m128, _mm_mask3_fmadd_round_ss(SS(a), SS(b), SS(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_10, __m128, _mm_fmadd_round_ss(SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask_10, __m128d, _mm_mask_fmadd_round_sd(SD(a), M8, SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_maskz_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_maskz_10, __m128d, _mm_maskz_fmadd_round_sd(M8, SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask3_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask3_10, __m128d, _mm_mask3_fmadd_round_sd(SD(a), SD(b), SD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_10, __m128d, _mm_fmadd_round_sd(SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask_10, __m128, _mm_mask_fmsub_round_ss(SS(a), M8, SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_maskz_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_maskz_10, __m128, _mm_maskz_fmsub_round_ss(M8, SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask3_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask3_10, __m128, _mm_mask3_fmsub_round_ss(SS(a), SS(b), SS(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_10, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_10, __m128, _mm_fmsub_round_ss(SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask_10, __m128d, _mm_mask_fmsub_round_sd(SD(a), M8, SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_maskz_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_maskz_10, __m128d, _mm_maskz_fmsub_round_sd(M8, SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask3_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask3_10, __m128d, _mm_mask3_fmsub_round_sd(SD(a), SD(b), SD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_10, __m128d, _mm_fmsub_round_sd(SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask_10, __m128, _mm_mask_fnmadd_round_ss(SS(a), M8, SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_maskz_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_maskz_10, __m128, _mm_maskz_fnmadd_round_ss(M8, SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask3_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask3_10, __m128, _mm_mask3_fnmadd_round_ss(SS(a), SS(b), SS(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_10, __m128, _mm_fnmadd_round_ss(SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask_10, __m128d, _mm_mask_fnmadd_round_sd(SD(a), M8, SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_maskz_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_maskz_10, __m128d, _mm_maskz_fnmadd_round_sd(M8, SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask3_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask3_10, __m128d, _mm_mask3_fnmadd_round_sd(SD(a), SD(b), SD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_10, __m128d, _mm_fnmadd_round_sd(SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask_10, __m128, _mm_mask_fnmsub_round_ss(SS(a), M8, SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_maskz_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_maskz_10, __m128, _mm_maskz_fnmsub_round_ss(M8, SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask3_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask3_10, __m128, _mm_mask3_fnmsub_round_ss(SS(a), SS(b), SS(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_10, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{ru-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_10, __m128, _mm_fnmsub_round_ss(SS(a), SS(b), SS(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask_10, __m128d, _mm_mask_fnmsub_round_sd(SD(a), M8, SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_maskz_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_maskz_10, __m128d, _mm_maskz_fnmsub_round_sd(M8, SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask3_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask3_10, __m128d, _mm_mask3_fnmsub_round_sd(SD(a), SD(b), SD(c), M8, 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_10, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{ru-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_10, __m128d, _mm_fnmsub_round_sd(SD(a), SD(b), SD(c), 10))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_11, __m512, UN(__m512, , "vfmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmadd_ps_11, __m512, _mm512_fmadd_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask_11, __m512, _mm512_mask_fmadd_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_maskz_11, __m512, _mm512_maskz_fmadd_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmadd_ps_mask3_11, __m512, _mm512_mask3_fmadd_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_11, __m512d, UN(__m512d, , "vfmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmadd_pd_11, __m512d, _mm512_fmadd_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask_11, __m512d, _mm512_mask_fmadd_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_maskz_11, __m512d, _mm512_maskz_fmadd_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmadd_pd_mask3_11, __m512d, _mm512_mask3_fmadd_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_11, __m512, UN(__m512, , "vfmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsub_ps_11, __m512, _mm512_fmsub_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask_11, __m512, _mm512_mask_fmsub_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_maskz_11, __m512, _mm512_maskz_fmsub_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsub_ps_mask3_11, __m512, _mm512_mask3_fmsub_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_11, __m512d, UN(__m512d, , "vfmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsub_pd_11, __m512d, _mm512_fmsub_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask_11, __m512d, _mm512_mask_fmsub_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_maskz_11, __m512d, _mm512_maskz_fmsub_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsub_pd_mask3_11, __m512d, _mm512_mask3_fmsub_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_11, __m512, UN(__m512, , "vfnmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmadd_ps_11, __m512, _mm512_fnmadd_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask_11, __m512, _mm512_mask_fnmadd_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_maskz_11, __m512, _mm512_maskz_fnmadd_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmadd_ps_mask3_11, __m512, _mm512_mask3_fnmadd_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_11, __m512d, UN(__m512d, , "vfnmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmadd_pd_11, __m512d, _mm512_fnmadd_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask_11, __m512d, _mm512_mask_fnmadd_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_maskz_11, __m512d, _mm512_maskz_fnmadd_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmadd_pd_mask3_11, __m512d, _mm512_mask3_fnmadd_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_11, __m512, UN(__m512, , "vfnmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fnmsub_ps_11, __m512, _mm512_fnmsub_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask_11, __m512, _mm512_mask_fnmsub_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfnmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_maskz_11, __m512, _mm512_maskz_fnmsub_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfnmsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fnmsub_ps_mask3_11, __m512, _mm512_mask3_fnmsub_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_11, __m512d, UN(__m512d, , "vfnmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fnmsub_pd_11, __m512d, _mm512_fnmsub_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask_11, __m512d, _mm512_mask_fnmsub_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_maskz_11, __m512d, _mm512_maskz_fnmsub_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfnmsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fnmsub_pd_mask3_11, __m512d, _mm512_mask3_fnmsub_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_11, __m512, UN(__m512, , "vfmaddsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmaddsub_ps_11, __m512, _mm512_fmaddsub_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask_11, __m512, _mm512_mask_fmaddsub_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_maskz_11, __m512, _mm512_maskz_fmaddsub_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmaddsub231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmaddsub_ps_mask3_11, __m512, _mm512_mask3_fmaddsub_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_11, __m512d, UN(__m512d, , "vfmaddsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmaddsub_pd_11, __m512d, _mm512_fmaddsub_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask_11, __m512d, _mm512_mask_fmaddsub_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_maskz_11, __m512d, _mm512_maskz_fmaddsub_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmaddsub_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmaddsub231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmaddsub_pd_mask3_11, __m512d, _mm512_mask3_fmaddsub_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_11, __m512, UN(__m512, , "vfmsubadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c)))
#else
VOP(fmsubadd_ps_11, __m512, _mm512_fmsubadd_round_ps(PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask_11, __m512, _mm512_mask_mov_ps(PS(a), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask_11, __m512, _mm512_mask_fmsubadd_round_ps(PS(a), M16, PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_maskz_11, __m512, _mm512_maskz_mov_ps(M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_maskz_11, __m512, _mm512_maskz_fmsubadd_round_ps(M16, PS(a), PS(b), PS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_ps_mask3_11, __m512, _mm512_mask_mov_ps(PS(c), M16, UN(__m512, , "vfmsubadd231ps", 0, "%{rz-sae%}", PS(a), PS(b), PS(c))))
#else
VOP(fmsubadd_ps_mask3_11, __m512, _mm512_mask3_fmsubadd_round_ps(PS(a), PS(b), PS(c), M16, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_11, __m512d, UN(__m512d, , "vfmsubadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c)))
#else
VOP(fmsubadd_pd_11, __m512d, _mm512_fmsubadd_round_pd(PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask_11, __m512d, _mm512_mask_mov_pd(PD(a), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask_11, __m512d, _mm512_mask_fmsubadd_round_pd(PD(a), M8, PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_maskz_11, __m512d, _mm512_maskz_mov_pd(M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_maskz_11, __m512d, _mm512_maskz_fmsubadd_round_pd(M8, PD(a), PD(b), PD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsubadd_pd_mask3_11, __m512d, _mm512_mask_mov_pd(PD(c), M8, UN(__m512d, , "vfmsubadd231pd", 0, "%{rz-sae%}", PD(a), PD(b), PD(c))))
#else
VOP(fmsubadd_pd_mask3_11, __m512d, _mm512_mask3_fmsubadd_round_pd(PD(a), PD(b), PD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask_11, __m128, _mm_mask_fmadd_round_ss(SS(a), M8, SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_maskz_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_maskz_11, __m128, _mm_maskz_fmadd_round_ss(M8, SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_mask3_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_mask3_11, __m128, _mm_mask3_fmadd_round_ss(SS(a), SS(b), SS(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_ss_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_ss_11, __m128, _mm_fmadd_round_ss(SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask_11, __m128d, _mm_mask_fmadd_round_sd(SD(a), M8, SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_maskz_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_maskz_11, __m128d, _mm_maskz_fmadd_round_sd(M8, SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_mask3_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_mask3_11, __m128d, _mm_mask3_fmadd_round_sd(SD(a), SD(b), SD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmadd_sd_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmadd_sd_11, __m128d, _mm_fmadd_round_sd(SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask_11, __m128, _mm_mask_fmsub_round_ss(SS(a), M8, SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_maskz_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_maskz_11, __m128, _mm_maskz_fmsub_round_ss(M8, SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_mask3_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_mask3_11, __m128, _mm_mask3_fmsub_round_ss(SS(a), SS(b), SS(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_ss_11, __m128, ({ __m128 f_ = UN(__m128, , "vfmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_ss_11, __m128, _mm_fmsub_round_ss(SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask_11, __m128d, _mm_mask_fmsub_round_sd(SD(a), M8, SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_maskz_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_maskz_11, __m128d, _mm_maskz_fmsub_round_sd(M8, SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_mask3_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_mask3_11, __m128d, _mm_mask3_fmsub_round_sd(SD(a), SD(b), SD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fmsub_sd_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fmsub_sd_11, __m128d, _mm_fmsub_round_sd(SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask_11, __m128, _mm_mask_fnmadd_round_ss(SS(a), M8, SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_maskz_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_maskz_11, __m128, _mm_maskz_fnmadd_round_ss(M8, SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_mask3_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_mask3_11, __m128, _mm_mask3_fnmadd_round_ss(SS(a), SS(b), SS(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_ss_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmadd231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_ss_11, __m128, _mm_fnmadd_round_ss(SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask_11, __m128d, _mm_mask_fnmadd_round_sd(SD(a), M8, SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_maskz_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_maskz_11, __m128d, _mm_maskz_fnmadd_round_sd(M8, SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_mask3_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_mask3_11, __m128d, _mm_mask3_fnmadd_round_sd(SD(a), SD(b), SD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmadd_sd_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmadd231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmadd_sd_11, __m128d, _mm_fnmadd_round_sd(SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask_11, __m128, _mm_mask_fnmsub_round_ss(SS(a), M8, SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_maskz_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = ((__m128){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_maskz_11, __m128, _mm_maskz_fnmsub_round_ss(M8, SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_mask3_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(c); __m128 p_ = SS(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_mask3_11, __m128, _mm_mask3_fnmsub_round_ss(SS(a), SS(b), SS(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_ss_11, __m128, ({ __m128 f_ = UN(__m128, , "vfnmsub231ss", 0, "%{rz-sae%}", SS(a), SS(b), SS(c)); __m128 u_ = SS(a); __m128 p_ = SS(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_ss_11, __m128, _mm_fnmsub_round_ss(SS(a), SS(b), SS(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask_11, __m128d, _mm_mask_fnmsub_round_sd(SD(a), M8, SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_maskz_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = ((__m128d){0}); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_maskz_11, __m128d, _mm_maskz_fnmsub_round_sd(M8, SD(a), SD(b), SD(c), 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_mask3_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(c); __m128d p_ = SD(c); u_[0] = (m & 1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_mask3_11, __m128d, _mm_mask3_fnmsub_round_sd(SD(a), SD(b), SD(c), M8, 11))
#endif
#ifdef FMA_ASM_ORACLE
VOP(fnmsub_sd_11, __m128d, ({ __m128d f_ = UN(__m128d, , "vfnmsub231sd", 0, "%{rz-sae%}", SD(a), SD(b), SD(c)); __m128d u_ = SD(a); __m128d p_ = SD(a); u_[0] = (1) ? f_[0] : p_[0]; u_; }))
#else
VOP(fnmsub_sd_11, __m128d, _mm_fnmsub_round_sd(SD(a), SD(b), SD(c), 11))
#endif
static const struct opent ops[] = {
    {"fmadd_ps_8", fmadd_ps_8, 0},
    {"fmadd_ps_mask_8", fmadd_ps_mask_8, 0},
    {"fmadd_ps_maskz_8", fmadd_ps_maskz_8, 0},
    {"fmadd_ps_mask3_8", fmadd_ps_mask3_8, 0},
    {"fmadd_pd_8", fmadd_pd_8, 1},
    {"fmadd_pd_mask_8", fmadd_pd_mask_8, 1},
    {"fmadd_pd_maskz_8", fmadd_pd_maskz_8, 1},
    {"fmadd_pd_mask3_8", fmadd_pd_mask3_8, 1},
    {"fmsub_ps_8", fmsub_ps_8, 0},
    {"fmsub_ps_mask_8", fmsub_ps_mask_8, 0},
    {"fmsub_ps_maskz_8", fmsub_ps_maskz_8, 0},
    {"fmsub_ps_mask3_8", fmsub_ps_mask3_8, 0},
    {"fmsub_pd_8", fmsub_pd_8, 1},
    {"fmsub_pd_mask_8", fmsub_pd_mask_8, 1},
    {"fmsub_pd_maskz_8", fmsub_pd_maskz_8, 1},
    {"fmsub_pd_mask3_8", fmsub_pd_mask3_8, 1},
    {"fnmadd_ps_8", fnmadd_ps_8, 0},
    {"fnmadd_ps_mask_8", fnmadd_ps_mask_8, 0},
    {"fnmadd_ps_maskz_8", fnmadd_ps_maskz_8, 0},
    {"fnmadd_ps_mask3_8", fnmadd_ps_mask3_8, 0},
    {"fnmadd_pd_8", fnmadd_pd_8, 1},
    {"fnmadd_pd_mask_8", fnmadd_pd_mask_8, 1},
    {"fnmadd_pd_maskz_8", fnmadd_pd_maskz_8, 1},
    {"fnmadd_pd_mask3_8", fnmadd_pd_mask3_8, 1},
    {"fnmsub_ps_8", fnmsub_ps_8, 0},
    {"fnmsub_ps_mask_8", fnmsub_ps_mask_8, 0},
    {"fnmsub_ps_maskz_8", fnmsub_ps_maskz_8, 0},
    {"fnmsub_ps_mask3_8", fnmsub_ps_mask3_8, 0},
    {"fnmsub_pd_8", fnmsub_pd_8, 1},
    {"fnmsub_pd_mask_8", fnmsub_pd_mask_8, 1},
    {"fnmsub_pd_maskz_8", fnmsub_pd_maskz_8, 1},
    {"fnmsub_pd_mask3_8", fnmsub_pd_mask3_8, 1},
    {"fmaddsub_ps_8", fmaddsub_ps_8, 0},
    {"fmaddsub_ps_mask_8", fmaddsub_ps_mask_8, 0},
    {"fmaddsub_ps_maskz_8", fmaddsub_ps_maskz_8, 0},
    {"fmaddsub_ps_mask3_8", fmaddsub_ps_mask3_8, 0},
    {"fmaddsub_pd_8", fmaddsub_pd_8, 1},
    {"fmaddsub_pd_mask_8", fmaddsub_pd_mask_8, 1},
    {"fmaddsub_pd_maskz_8", fmaddsub_pd_maskz_8, 1},
    {"fmaddsub_pd_mask3_8", fmaddsub_pd_mask3_8, 1},
    {"fmsubadd_ps_8", fmsubadd_ps_8, 0},
    {"fmsubadd_ps_mask_8", fmsubadd_ps_mask_8, 0},
    {"fmsubadd_ps_maskz_8", fmsubadd_ps_maskz_8, 0},
    {"fmsubadd_ps_mask3_8", fmsubadd_ps_mask3_8, 0},
    {"fmsubadd_pd_8", fmsubadd_pd_8, 1},
    {"fmsubadd_pd_mask_8", fmsubadd_pd_mask_8, 1},
    {"fmsubadd_pd_maskz_8", fmsubadd_pd_maskz_8, 1},
    {"fmsubadd_pd_mask3_8", fmsubadd_pd_mask3_8, 1},
    {"fmadd_ss_mask_8", fmadd_ss_mask_8, 0},
    {"fmadd_ss_maskz_8", fmadd_ss_maskz_8, 0},
    {"fmadd_ss_mask3_8", fmadd_ss_mask3_8, 0},
    {"fmadd_ss_8", fmadd_ss_8, 0},
    {"fmadd_sd_mask_8", fmadd_sd_mask_8, 1},
    {"fmadd_sd_maskz_8", fmadd_sd_maskz_8, 1},
    {"fmadd_sd_mask3_8", fmadd_sd_mask3_8, 1},
    {"fmadd_sd_8", fmadd_sd_8, 1},
    {"fmsub_ss_mask_8", fmsub_ss_mask_8, 0},
    {"fmsub_ss_maskz_8", fmsub_ss_maskz_8, 0},
    {"fmsub_ss_mask3_8", fmsub_ss_mask3_8, 0},
    {"fmsub_ss_8", fmsub_ss_8, 0},
    {"fmsub_sd_mask_8", fmsub_sd_mask_8, 1},
    {"fmsub_sd_maskz_8", fmsub_sd_maskz_8, 1},
    {"fmsub_sd_mask3_8", fmsub_sd_mask3_8, 1},
    {"fmsub_sd_8", fmsub_sd_8, 1},
    {"fnmadd_ss_mask_8", fnmadd_ss_mask_8, 0},
    {"fnmadd_ss_maskz_8", fnmadd_ss_maskz_8, 0},
    {"fnmadd_ss_mask3_8", fnmadd_ss_mask3_8, 0},
    {"fnmadd_ss_8", fnmadd_ss_8, 0},
    {"fnmadd_sd_mask_8", fnmadd_sd_mask_8, 1},
    {"fnmadd_sd_maskz_8", fnmadd_sd_maskz_8, 1},
    {"fnmadd_sd_mask3_8", fnmadd_sd_mask3_8, 1},
    {"fnmadd_sd_8", fnmadd_sd_8, 1},
    {"fnmsub_ss_mask_8", fnmsub_ss_mask_8, 0},
    {"fnmsub_ss_maskz_8", fnmsub_ss_maskz_8, 0},
    {"fnmsub_ss_mask3_8", fnmsub_ss_mask3_8, 0},
    {"fnmsub_ss_8", fnmsub_ss_8, 0},
    {"fnmsub_sd_mask_8", fnmsub_sd_mask_8, 1},
    {"fnmsub_sd_maskz_8", fnmsub_sd_maskz_8, 1},
    {"fnmsub_sd_mask3_8", fnmsub_sd_mask3_8, 1},
    {"fnmsub_sd_8", fnmsub_sd_8, 1},
    {"fmadd_ps_9", fmadd_ps_9, 0},
    {"fmadd_ps_mask_9", fmadd_ps_mask_9, 0},
    {"fmadd_ps_maskz_9", fmadd_ps_maskz_9, 0},
    {"fmadd_ps_mask3_9", fmadd_ps_mask3_9, 0},
    {"fmadd_pd_9", fmadd_pd_9, 1},
    {"fmadd_pd_mask_9", fmadd_pd_mask_9, 1},
    {"fmadd_pd_maskz_9", fmadd_pd_maskz_9, 1},
    {"fmadd_pd_mask3_9", fmadd_pd_mask3_9, 1},
    {"fmsub_ps_9", fmsub_ps_9, 0},
    {"fmsub_ps_mask_9", fmsub_ps_mask_9, 0},
    {"fmsub_ps_maskz_9", fmsub_ps_maskz_9, 0},
    {"fmsub_ps_mask3_9", fmsub_ps_mask3_9, 0},
    {"fmsub_pd_9", fmsub_pd_9, 1},
    {"fmsub_pd_mask_9", fmsub_pd_mask_9, 1},
    {"fmsub_pd_maskz_9", fmsub_pd_maskz_9, 1},
    {"fmsub_pd_mask3_9", fmsub_pd_mask3_9, 1},
    {"fnmadd_ps_9", fnmadd_ps_9, 0},
    {"fnmadd_ps_mask_9", fnmadd_ps_mask_9, 0},
    {"fnmadd_ps_maskz_9", fnmadd_ps_maskz_9, 0},
    {"fnmadd_ps_mask3_9", fnmadd_ps_mask3_9, 0},
    {"fnmadd_pd_9", fnmadd_pd_9, 1},
    {"fnmadd_pd_mask_9", fnmadd_pd_mask_9, 1},
    {"fnmadd_pd_maskz_9", fnmadd_pd_maskz_9, 1},
    {"fnmadd_pd_mask3_9", fnmadd_pd_mask3_9, 1},
    {"fnmsub_ps_9", fnmsub_ps_9, 0},
    {"fnmsub_ps_mask_9", fnmsub_ps_mask_9, 0},
    {"fnmsub_ps_maskz_9", fnmsub_ps_maskz_9, 0},
    {"fnmsub_ps_mask3_9", fnmsub_ps_mask3_9, 0},
    {"fnmsub_pd_9", fnmsub_pd_9, 1},
    {"fnmsub_pd_mask_9", fnmsub_pd_mask_9, 1},
    {"fnmsub_pd_maskz_9", fnmsub_pd_maskz_9, 1},
    {"fnmsub_pd_mask3_9", fnmsub_pd_mask3_9, 1},
    {"fmaddsub_ps_9", fmaddsub_ps_9, 0},
    {"fmaddsub_ps_mask_9", fmaddsub_ps_mask_9, 0},
    {"fmaddsub_ps_maskz_9", fmaddsub_ps_maskz_9, 0},
    {"fmaddsub_ps_mask3_9", fmaddsub_ps_mask3_9, 0},
    {"fmaddsub_pd_9", fmaddsub_pd_9, 1},
    {"fmaddsub_pd_mask_9", fmaddsub_pd_mask_9, 1},
    {"fmaddsub_pd_maskz_9", fmaddsub_pd_maskz_9, 1},
    {"fmaddsub_pd_mask3_9", fmaddsub_pd_mask3_9, 1},
    {"fmsubadd_ps_9", fmsubadd_ps_9, 0},
    {"fmsubadd_ps_mask_9", fmsubadd_ps_mask_9, 0},
    {"fmsubadd_ps_maskz_9", fmsubadd_ps_maskz_9, 0},
    {"fmsubadd_ps_mask3_9", fmsubadd_ps_mask3_9, 0},
    {"fmsubadd_pd_9", fmsubadd_pd_9, 1},
    {"fmsubadd_pd_mask_9", fmsubadd_pd_mask_9, 1},
    {"fmsubadd_pd_maskz_9", fmsubadd_pd_maskz_9, 1},
    {"fmsubadd_pd_mask3_9", fmsubadd_pd_mask3_9, 1},
    {"fmadd_ss_mask_9", fmadd_ss_mask_9, 0},
    {"fmadd_ss_maskz_9", fmadd_ss_maskz_9, 0},
    {"fmadd_ss_mask3_9", fmadd_ss_mask3_9, 0},
    {"fmadd_ss_9", fmadd_ss_9, 0},
    {"fmadd_sd_mask_9", fmadd_sd_mask_9, 1},
    {"fmadd_sd_maskz_9", fmadd_sd_maskz_9, 1},
    {"fmadd_sd_mask3_9", fmadd_sd_mask3_9, 1},
    {"fmadd_sd_9", fmadd_sd_9, 1},
    {"fmsub_ss_mask_9", fmsub_ss_mask_9, 0},
    {"fmsub_ss_maskz_9", fmsub_ss_maskz_9, 0},
    {"fmsub_ss_mask3_9", fmsub_ss_mask3_9, 0},
    {"fmsub_ss_9", fmsub_ss_9, 0},
    {"fmsub_sd_mask_9", fmsub_sd_mask_9, 1},
    {"fmsub_sd_maskz_9", fmsub_sd_maskz_9, 1},
    {"fmsub_sd_mask3_9", fmsub_sd_mask3_9, 1},
    {"fmsub_sd_9", fmsub_sd_9, 1},
    {"fnmadd_ss_mask_9", fnmadd_ss_mask_9, 0},
    {"fnmadd_ss_maskz_9", fnmadd_ss_maskz_9, 0},
    {"fnmadd_ss_mask3_9", fnmadd_ss_mask3_9, 0},
    {"fnmadd_ss_9", fnmadd_ss_9, 0},
    {"fnmadd_sd_mask_9", fnmadd_sd_mask_9, 1},
    {"fnmadd_sd_maskz_9", fnmadd_sd_maskz_9, 1},
    {"fnmadd_sd_mask3_9", fnmadd_sd_mask3_9, 1},
    {"fnmadd_sd_9", fnmadd_sd_9, 1},
    {"fnmsub_ss_mask_9", fnmsub_ss_mask_9, 0},
    {"fnmsub_ss_maskz_9", fnmsub_ss_maskz_9, 0},
    {"fnmsub_ss_mask3_9", fnmsub_ss_mask3_9, 0},
    {"fnmsub_ss_9", fnmsub_ss_9, 0},
    {"fnmsub_sd_mask_9", fnmsub_sd_mask_9, 1},
    {"fnmsub_sd_maskz_9", fnmsub_sd_maskz_9, 1},
    {"fnmsub_sd_mask3_9", fnmsub_sd_mask3_9, 1},
    {"fnmsub_sd_9", fnmsub_sd_9, 1},
    {"fmadd_ps_10", fmadd_ps_10, 0},
    {"fmadd_ps_mask_10", fmadd_ps_mask_10, 0},
    {"fmadd_ps_maskz_10", fmadd_ps_maskz_10, 0},
    {"fmadd_ps_mask3_10", fmadd_ps_mask3_10, 0},
    {"fmadd_pd_10", fmadd_pd_10, 1},
    {"fmadd_pd_mask_10", fmadd_pd_mask_10, 1},
    {"fmadd_pd_maskz_10", fmadd_pd_maskz_10, 1},
    {"fmadd_pd_mask3_10", fmadd_pd_mask3_10, 1},
    {"fmsub_ps_10", fmsub_ps_10, 0},
    {"fmsub_ps_mask_10", fmsub_ps_mask_10, 0},
    {"fmsub_ps_maskz_10", fmsub_ps_maskz_10, 0},
    {"fmsub_ps_mask3_10", fmsub_ps_mask3_10, 0},
    {"fmsub_pd_10", fmsub_pd_10, 1},
    {"fmsub_pd_mask_10", fmsub_pd_mask_10, 1},
    {"fmsub_pd_maskz_10", fmsub_pd_maskz_10, 1},
    {"fmsub_pd_mask3_10", fmsub_pd_mask3_10, 1},
    {"fnmadd_ps_10", fnmadd_ps_10, 0},
    {"fnmadd_ps_mask_10", fnmadd_ps_mask_10, 0},
    {"fnmadd_ps_maskz_10", fnmadd_ps_maskz_10, 0},
    {"fnmadd_ps_mask3_10", fnmadd_ps_mask3_10, 0},
    {"fnmadd_pd_10", fnmadd_pd_10, 1},
    {"fnmadd_pd_mask_10", fnmadd_pd_mask_10, 1},
    {"fnmadd_pd_maskz_10", fnmadd_pd_maskz_10, 1},
    {"fnmadd_pd_mask3_10", fnmadd_pd_mask3_10, 1},
    {"fnmsub_ps_10", fnmsub_ps_10, 0},
    {"fnmsub_ps_mask_10", fnmsub_ps_mask_10, 0},
    {"fnmsub_ps_maskz_10", fnmsub_ps_maskz_10, 0},
    {"fnmsub_ps_mask3_10", fnmsub_ps_mask3_10, 0},
    {"fnmsub_pd_10", fnmsub_pd_10, 1},
    {"fnmsub_pd_mask_10", fnmsub_pd_mask_10, 1},
    {"fnmsub_pd_maskz_10", fnmsub_pd_maskz_10, 1},
    {"fnmsub_pd_mask3_10", fnmsub_pd_mask3_10, 1},
    {"fmaddsub_ps_10", fmaddsub_ps_10, 0},
    {"fmaddsub_ps_mask_10", fmaddsub_ps_mask_10, 0},
    {"fmaddsub_ps_maskz_10", fmaddsub_ps_maskz_10, 0},
    {"fmaddsub_ps_mask3_10", fmaddsub_ps_mask3_10, 0},
    {"fmaddsub_pd_10", fmaddsub_pd_10, 1},
    {"fmaddsub_pd_mask_10", fmaddsub_pd_mask_10, 1},
    {"fmaddsub_pd_maskz_10", fmaddsub_pd_maskz_10, 1},
    {"fmaddsub_pd_mask3_10", fmaddsub_pd_mask3_10, 1},
    {"fmsubadd_ps_10", fmsubadd_ps_10, 0},
    {"fmsubadd_ps_mask_10", fmsubadd_ps_mask_10, 0},
    {"fmsubadd_ps_maskz_10", fmsubadd_ps_maskz_10, 0},
    {"fmsubadd_ps_mask3_10", fmsubadd_ps_mask3_10, 0},
    {"fmsubadd_pd_10", fmsubadd_pd_10, 1},
    {"fmsubadd_pd_mask_10", fmsubadd_pd_mask_10, 1},
    {"fmsubadd_pd_maskz_10", fmsubadd_pd_maskz_10, 1},
    {"fmsubadd_pd_mask3_10", fmsubadd_pd_mask3_10, 1},
    {"fmadd_ss_mask_10", fmadd_ss_mask_10, 0},
    {"fmadd_ss_maskz_10", fmadd_ss_maskz_10, 0},
    {"fmadd_ss_mask3_10", fmadd_ss_mask3_10, 0},
    {"fmadd_ss_10", fmadd_ss_10, 0},
    {"fmadd_sd_mask_10", fmadd_sd_mask_10, 1},
    {"fmadd_sd_maskz_10", fmadd_sd_maskz_10, 1},
    {"fmadd_sd_mask3_10", fmadd_sd_mask3_10, 1},
    {"fmadd_sd_10", fmadd_sd_10, 1},
    {"fmsub_ss_mask_10", fmsub_ss_mask_10, 0},
    {"fmsub_ss_maskz_10", fmsub_ss_maskz_10, 0},
    {"fmsub_ss_mask3_10", fmsub_ss_mask3_10, 0},
    {"fmsub_ss_10", fmsub_ss_10, 0},
    {"fmsub_sd_mask_10", fmsub_sd_mask_10, 1},
    {"fmsub_sd_maskz_10", fmsub_sd_maskz_10, 1},
    {"fmsub_sd_mask3_10", fmsub_sd_mask3_10, 1},
    {"fmsub_sd_10", fmsub_sd_10, 1},
    {"fnmadd_ss_mask_10", fnmadd_ss_mask_10, 0},
    {"fnmadd_ss_maskz_10", fnmadd_ss_maskz_10, 0},
    {"fnmadd_ss_mask3_10", fnmadd_ss_mask3_10, 0},
    {"fnmadd_ss_10", fnmadd_ss_10, 0},
    {"fnmadd_sd_mask_10", fnmadd_sd_mask_10, 1},
    {"fnmadd_sd_maskz_10", fnmadd_sd_maskz_10, 1},
    {"fnmadd_sd_mask3_10", fnmadd_sd_mask3_10, 1},
    {"fnmadd_sd_10", fnmadd_sd_10, 1},
    {"fnmsub_ss_mask_10", fnmsub_ss_mask_10, 0},
    {"fnmsub_ss_maskz_10", fnmsub_ss_maskz_10, 0},
    {"fnmsub_ss_mask3_10", fnmsub_ss_mask3_10, 0},
    {"fnmsub_ss_10", fnmsub_ss_10, 0},
    {"fnmsub_sd_mask_10", fnmsub_sd_mask_10, 1},
    {"fnmsub_sd_maskz_10", fnmsub_sd_maskz_10, 1},
    {"fnmsub_sd_mask3_10", fnmsub_sd_mask3_10, 1},
    {"fnmsub_sd_10", fnmsub_sd_10, 1},
    {"fmadd_ps_11", fmadd_ps_11, 0},
    {"fmadd_ps_mask_11", fmadd_ps_mask_11, 0},
    {"fmadd_ps_maskz_11", fmadd_ps_maskz_11, 0},
    {"fmadd_ps_mask3_11", fmadd_ps_mask3_11, 0},
    {"fmadd_pd_11", fmadd_pd_11, 1},
    {"fmadd_pd_mask_11", fmadd_pd_mask_11, 1},
    {"fmadd_pd_maskz_11", fmadd_pd_maskz_11, 1},
    {"fmadd_pd_mask3_11", fmadd_pd_mask3_11, 1},
    {"fmsub_ps_11", fmsub_ps_11, 0},
    {"fmsub_ps_mask_11", fmsub_ps_mask_11, 0},
    {"fmsub_ps_maskz_11", fmsub_ps_maskz_11, 0},
    {"fmsub_ps_mask3_11", fmsub_ps_mask3_11, 0},
    {"fmsub_pd_11", fmsub_pd_11, 1},
    {"fmsub_pd_mask_11", fmsub_pd_mask_11, 1},
    {"fmsub_pd_maskz_11", fmsub_pd_maskz_11, 1},
    {"fmsub_pd_mask3_11", fmsub_pd_mask3_11, 1},
    {"fnmadd_ps_11", fnmadd_ps_11, 0},
    {"fnmadd_ps_mask_11", fnmadd_ps_mask_11, 0},
    {"fnmadd_ps_maskz_11", fnmadd_ps_maskz_11, 0},
    {"fnmadd_ps_mask3_11", fnmadd_ps_mask3_11, 0},
    {"fnmadd_pd_11", fnmadd_pd_11, 1},
    {"fnmadd_pd_mask_11", fnmadd_pd_mask_11, 1},
    {"fnmadd_pd_maskz_11", fnmadd_pd_maskz_11, 1},
    {"fnmadd_pd_mask3_11", fnmadd_pd_mask3_11, 1},
    {"fnmsub_ps_11", fnmsub_ps_11, 0},
    {"fnmsub_ps_mask_11", fnmsub_ps_mask_11, 0},
    {"fnmsub_ps_maskz_11", fnmsub_ps_maskz_11, 0},
    {"fnmsub_ps_mask3_11", fnmsub_ps_mask3_11, 0},
    {"fnmsub_pd_11", fnmsub_pd_11, 1},
    {"fnmsub_pd_mask_11", fnmsub_pd_mask_11, 1},
    {"fnmsub_pd_maskz_11", fnmsub_pd_maskz_11, 1},
    {"fnmsub_pd_mask3_11", fnmsub_pd_mask3_11, 1},
    {"fmaddsub_ps_11", fmaddsub_ps_11, 0},
    {"fmaddsub_ps_mask_11", fmaddsub_ps_mask_11, 0},
    {"fmaddsub_ps_maskz_11", fmaddsub_ps_maskz_11, 0},
    {"fmaddsub_ps_mask3_11", fmaddsub_ps_mask3_11, 0},
    {"fmaddsub_pd_11", fmaddsub_pd_11, 1},
    {"fmaddsub_pd_mask_11", fmaddsub_pd_mask_11, 1},
    {"fmaddsub_pd_maskz_11", fmaddsub_pd_maskz_11, 1},
    {"fmaddsub_pd_mask3_11", fmaddsub_pd_mask3_11, 1},
    {"fmsubadd_ps_11", fmsubadd_ps_11, 0},
    {"fmsubadd_ps_mask_11", fmsubadd_ps_mask_11, 0},
    {"fmsubadd_ps_maskz_11", fmsubadd_ps_maskz_11, 0},
    {"fmsubadd_ps_mask3_11", fmsubadd_ps_mask3_11, 0},
    {"fmsubadd_pd_11", fmsubadd_pd_11, 1},
    {"fmsubadd_pd_mask_11", fmsubadd_pd_mask_11, 1},
    {"fmsubadd_pd_maskz_11", fmsubadd_pd_maskz_11, 1},
    {"fmsubadd_pd_mask3_11", fmsubadd_pd_mask3_11, 1},
    {"fmadd_ss_mask_11", fmadd_ss_mask_11, 0},
    {"fmadd_ss_maskz_11", fmadd_ss_maskz_11, 0},
    {"fmadd_ss_mask3_11", fmadd_ss_mask3_11, 0},
    {"fmadd_ss_11", fmadd_ss_11, 0},
    {"fmadd_sd_mask_11", fmadd_sd_mask_11, 1},
    {"fmadd_sd_maskz_11", fmadd_sd_maskz_11, 1},
    {"fmadd_sd_mask3_11", fmadd_sd_mask3_11, 1},
    {"fmadd_sd_11", fmadd_sd_11, 1},
    {"fmsub_ss_mask_11", fmsub_ss_mask_11, 0},
    {"fmsub_ss_maskz_11", fmsub_ss_maskz_11, 0},
    {"fmsub_ss_mask3_11", fmsub_ss_mask3_11, 0},
    {"fmsub_ss_11", fmsub_ss_11, 0},
    {"fmsub_sd_mask_11", fmsub_sd_mask_11, 1},
    {"fmsub_sd_maskz_11", fmsub_sd_maskz_11, 1},
    {"fmsub_sd_mask3_11", fmsub_sd_mask3_11, 1},
    {"fmsub_sd_11", fmsub_sd_11, 1},
    {"fnmadd_ss_mask_11", fnmadd_ss_mask_11, 0},
    {"fnmadd_ss_maskz_11", fnmadd_ss_maskz_11, 0},
    {"fnmadd_ss_mask3_11", fnmadd_ss_mask3_11, 0},
    {"fnmadd_ss_11", fnmadd_ss_11, 0},
    {"fnmadd_sd_mask_11", fnmadd_sd_mask_11, 1},
    {"fnmadd_sd_maskz_11", fnmadd_sd_maskz_11, 1},
    {"fnmadd_sd_mask3_11", fnmadd_sd_mask3_11, 1},
    {"fnmadd_sd_11", fnmadd_sd_11, 1},
    {"fnmsub_ss_mask_11", fnmsub_ss_mask_11, 0},
    {"fnmsub_ss_maskz_11", fnmsub_ss_maskz_11, 0},
    {"fnmsub_ss_mask3_11", fnmsub_ss_mask3_11, 0},
    {"fnmsub_ss_11", fnmsub_ss_11, 0},
    {"fnmsub_sd_mask_11", fnmsub_sd_mask_11, 1},
    {"fnmsub_sd_maskz_11", fnmsub_sd_maskz_11, 1},
    {"fnmsub_sd_mask3_11", fnmsub_sd_mask3_11, 1},
    {"fnmsub_sd_11", fnmsub_sd_11, 1},
};

// Addends near -a*b (cancellation, exact zeros), results near the overflow and the denormal
// boundaries, and ties: short significands.
static void prep_fma(V *a, V *b, V *c, int dbl, int it) {
  pair(a, b, dbl, it);
  fillv(c, dbl);
  for (int i = 0; i < (dbl ? 8 : 16); i++) {
    uint64_t r = rnd();
    int what = it % 6;
    if (what >= 4 && !(r & 3)) { // results at the ends of the exponent range
      int top = dbl ? 2046 : 254, man = dbl ? 52 : 23, bias = dbl ? 1023 : 127;
      int ea = (int)(1 + (r >> 8) % (top - 1)), target = (what == 4) ? top : (int)((r >> 32) % 60) - (dbl ? 54 : 25);
      int eb = target - ea + bias;
      if (eb < 1 || eb > top - 1) { ea = (target + bias) / 2; eb = target + bias - ea; }
      if (eb >= 1 && eb <= top - 1 && ea >= 1) {
        if (dbl) {
          a->q[i] = (a->q[i] & 0x800FFFFFFFFFFFFFull) | (uint64_t)ea << man;
          b->q[i] = (b->q[i] & 0x800FFFFFFFFFFFFFull) | (uint64_t)eb << man;
        } else {
          a->d[i] = (a->d[i] & 0x807FFFFFu) | (uint32_t)ea << man;
          b->d[i] = (b->d[i] & 0x807FFFFFu) | (uint32_t)eb << man;
        }
      }
    }
    if ((it & 3) == 2) { // ties: few significand bits
      if (dbl) { a->q[i] &= ~0x3FFFFFFull; b->q[i] &= ~0x3FFFFFFull; }
      else { a->d[i] &= ~0xFFFu; b->d[i] &= ~0xFFFu; }
    }
    if (r & 4) { // c = -(a*b) give or take a few bits
      if (dbl) {
        double x, y, p;
        memcpy(&x, &a->q[i], 8); memcpy(&y, &b->q[i], 8);
        p = x * y;
        uint64_t u;
        memcpy(&u, &p, 8);
        c->q[i] = u ^ ((r & 8) ? 0 : 0x8000000000000000ull) ^ ((r & 16) ? (r >> 40) & 3 : 0);
      } else {
        float x, y, p;
        memcpy(&x, &a->d[i], 4); memcpy(&y, &b->d[i], 4);
        p = x * y;
        uint32_t u;
        memcpy(&u, &p, 4);
        c->d[i] = u ^ ((r & 8) ? 0 : 0x80000000u) ^ ((r & 16) ? (uint32_t)(r >> 40) & 3 : 0);
      }
    }
  }
}
int main(void) {
  run_ops(ops, COUNTOF(ops), ITERS, prep_fma);
  return 0;
}
