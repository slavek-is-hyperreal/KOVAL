// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B mem512: llvm.x86.avx512.{s,u}itofp.round of 2 and 4 int64 elements, which Rust calls
// (clang writes plain conversions), so they are reached by name; operand 4 (MXCSR), the only one
// the 128 and 256-bit instructions have. -DCVT_ASM_ORACLE: the instructions themselves.
#include "float512_common.h"

__m128d cv_s2(__m128i, int) __asm__("llvm.x86.avx512.sitofp.round.v2f64.v2i64");
__m128d cv_u2(__m128i, int) __asm__("llvm.x86.avx512.uitofp.round.v2f64.v2i64");
__m256d cv_s4d(__m256i, int) __asm__("llvm.x86.avx512.sitofp.round.v4f64.v4i64");
__m256d cv_u4d(__m256i, int) __asm__("llvm.x86.avx512.uitofp.round.v4f64.v4i64");
__m128 cv_s4f(__m256i, int) __asm__("llvm.x86.avx512.sitofp.round.v4f32.v4i64");
__m128 cv_u4f(__m256i, int) __asm__("llvm.x86.avx512.uitofp.round.v4f32.v4i64");

#ifdef CVT_ASM_ORACLE
#define CV(name, R, I, fn, insn)                                                                \
  VOP(name, R, ({ R r_; I i_ = IN(I, a); __asm__(insn " %1, %0" : "=v"(r_) : "v"(i_)); r_; }))
#else
#define CV(name, R, I, fn, insn) VOP(name, R, fn(IN(I, a), 4))
#endif
CV(s2, __m128d, __m128i, cv_s2, "vcvtqq2pd")
CV(u2, __m128d, __m128i, cv_u2, "vcvtuqq2pd")
CV(s4d, __m256d, __m256i, cv_s4d, "vcvtqq2pd")
CV(u4d, __m256d, __m256i, cv_u4d, "vcvtuqq2pd")
CV(s4f, __m128, __m256i, cv_s4f, "vcvtqq2psy")
CV(u4f, __m128, __m256i, cv_u4f, "vcvtuqq2psy")
static const struct opent ops[] = {{"s2d", s2, 0}, {"u2d", u2, 0}, {"s4d", s4d, 0},
                                   {"u4d", u4d, 0}, {"s4f", s4f, 0}, {"u4f", u4f, 0}};
static void prep_int(V *a, V *b, V *c, int dbl, int it) {
  filli(a->q, 8);
  filli(b->q, 8);
  filli(c->q, 8);
}
int main(void) {
  run_ops(ops, COUNTOF(ops), 4000, prep_int);
  return 0;
}
