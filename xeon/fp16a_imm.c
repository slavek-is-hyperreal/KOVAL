// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: the immediates of getmant (all 16 interval and sign pairs), roundscale and reduce
// (every scale M, every rounding selection, the "no exceptions" bit) over every half value, under
// nearest and under round-up with FTZ and DAZ.
#include "fp16a_common.h"

#define GM(n, iv, sc) VOP(gm##n, __m512h, _mm512_getmant_ph(AH, (_MM_MANTISSA_NORM_ENUM)(iv), (_MM_MANTISSA_SIGN_ENUM)(sc)))
#define GM4(iv) GM(iv##0, iv, 0) GM(iv##1, iv, 1) GM(iv##2, iv, 2) GM(iv##3, iv, 3)
GM4(0) GM4(1) GM4(2) GM4(3)
#define IMMS(F)                                                                                  \
  F(00) F(10) F(20) F(30) F(40) F(50) F(60) F(70) F(80) F(90) F(A0) F(B0) F(C0) F(D0) F(E0) F(F0) \
  F(31) F(32) F(33) F(34) F(3A)
#define RS(i) VOP(rs##i, __m512h, _mm512_roundscale_ph(AH, 0x##i))
#define RD(i) VOP(rd##i, __m512h, _mm512_reduce_ph(AH, 0x##i))
IMMS(RS) IMMS(RD)

#define O(n) {#n, n, 0},
#define OG(iv) O(gm##iv##0) O(gm##iv##1) O(gm##iv##2) O(gm##iv##3)
#define ORS(i) O(rs##i)
#define ORD(i) O(rd##i)
static const struct opent ops[] = {OG(0) OG(1) OG(2) OG(3) IMMS(ORS) IMMS(ORD)};

int main(void) {
  static const int modes[] = {0, 5};
  for (unsigned k = 0; k < COUNTOF(ops); k++)
    for (int j = 0; j < 2; j++) {
      uint64_t h = SEED;
      for (uint32_t x = 0; x < 0x10000; x += 32) {
        V a, o;
        for (int i = 0; i < 32; i++)
          put16(&a, i, (uint16_t)(x + i));
        _mm_setcsr(csr_of[modes[j]]);
        ops[k].f(&a, &a, &a, 0, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, 64);
      }
      printf("%s-%s %016llx\n", ops[k].n, csr_name[modes[j]], (unsigned long long)h);
    }
  return 0;
}
