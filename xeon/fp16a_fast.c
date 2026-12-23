// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a, compiled with -ffast-math: the half arithmetic that clang writes as generic IR
// must still round as the instructions do in every MXCSR mode. Operands come from memory, without
// NaN (promised away by the option).
#include "fp16a_common.h"

#define BIN(op)                                                                                  \
  VOP(op##512, __m512h, _mm512_##op##_ph(AH, BH))                                                \
  VOP(op##128, __m128h, _mm_##op##_ph(AX, BX))                                                   \
  VOP(op##sh, __m128h, _mm_##op##_sh(AX, BX))
BIN(add) BIN(sub) BIN(mul) BIN(div)
VOP(sqrt512, __m512h, _mm512_sqrt_ph(AH))
VOP(sqrt128, __m128h, _mm_sqrt_ph(AX))
#define O(n) {#n, n, 0}
#define OB(op) O(op##512), O(op##128), O(op##sh)
static const struct opent ops[] = {OB(add), OB(sub), OB(mul), OB(div), O(sqrt512), O(sqrt128)};

int main(void) {
  run_ops(ops, COUNTOF(ops), 250, prep16_nonan);
  return 0;
}
