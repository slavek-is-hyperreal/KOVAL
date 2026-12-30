// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: vrcpph, vrsqrtph, vrcpsh, vrsqrtsh: every half value in every MXCSR mode, then
// the masked, zero-masked and scalar forms.
#include "fp16a_common.h"

#define M32 (__mmask32)m
#define M16 (__mmask16)m
#define M8 (__mmask8)m
#define F(op)                                                                                      \
  VOP(op##512, __m512h, _mm512_##op##_ph(AH))                                                      \
  VOP(op##512m, __m512h, _mm512_mask_##op##_ph(CH, M32, AH))                                       \
  VOP(op##256z, __m256h, _mm256_maskz_##op##_ph(M16, AY))                                          \
  VOP(op##128m, __m128h, _mm_mask_##op##_ph(CX, M8, AX))                                           \
  VOP(op##sh, __m128h, _mm_##op##_sh(AX, BX))                                                      \
  VOP(op##shm, __m128h, _mm_mask_##op##_sh(CX, M8, AX, BX))                                        \
  VOP(op##shz, __m128h, _mm_maskz_##op##_sh(M8, AX, BX))
F(rcp) F(rsqrt)
#define O(n) {#n, n, 0}
#define OF(op) O(op##512), O(op##512m), O(op##256z), O(op##128m), O(op##sh), O(op##shm), O(op##shz)
static const struct opent ops[] = {OF(rcp), OF(rsqrt)};
static const struct opent all[] = {O(rcp512), O(rsqrt512)};

int main(void) {
  run_ops(ops, COUNTOF(ops), 100, prep16);
  for (unsigned k = 0; k < COUNTOF(all); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      for (uint32_t x = 0; x < 0x10000; x += 32) {
        V a, o;
        for (int i = 0; i < 32; i++)
          put16(&a, i, (uint16_t)(x + i));
        _mm_setcsr(csr_of[m]);
        all[k].f(&a, &a, &a, 0, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, 64);
      }
      printf("all%s-%s %016llx\n", all[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
