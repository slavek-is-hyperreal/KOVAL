// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// vcvtps2ph: every immediate under every MXCSR mode (RC and DAZ are obeyed).
#include "float512_common.h"
typedef union { uint32_t u[8]; __m256 y; __m128 x; } S;
#define OP(k)                                                                  \
  __attribute__((noinline)) static uint64_t imm##k(const S *a, uint64_t h) {  \
    __m128i r = _mm_cvtps_ph(*(const volatile __m128 *)a, k);                  \
    h = fnv_m128(h, r);                                                        \
    r = _mm256_cvtps_ph(*(const volatile __m256 *)a, k);                       \
    return fnv_m128(h, r);                                                     \
  }
OP(0) OP(1) OP(2) OP(3) OP(4) OP(5) OP(6) OP(7)
static uint64_t (*const ops[8])(const S *, uint64_t) = {imm0, imm1, imm2, imm3, imm4, imm5, imm6, imm7};
int main(void) {
  for (int k = 0; k < 8; k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x1234567 + k;
      for (int it = 0; it < 3000; it++) {
        S a;
        fill32(a.u, 8);
        _mm_setcsr(csr_of[m]);
        h = ops[k](&a, h);
        _mm_setcsr(0x1F80);
      }
      printf("imm%d-%s %016llx\n", k, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
