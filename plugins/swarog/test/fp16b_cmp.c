// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: compares with all 32 predicates (packed, scalar, comi / ucomi) and fpclass
// with all 256 immediates. Every half value is the first operand of a compare against itself,
// its negation, its neighbour and a set of edge values; every half value meets every immediate.
#include "fp16b_common.h"

#define A128H IN(__m128h, a)
#define B128H IN(__m128h, c)
#define A256H IN(__m256h, a)
#define B256H IN(__m256h, c)
#define A512H IN(__m512h, a)
#define B512H IN(__m512h, c)
#define M8 (__mmask8)m
#define M16 (__mmask16)m
#define M32 (__mmask32)m
#define SAE _MM_FROUND_NO_EXC

#define P32(X) X(0) X(1) X(2) X(3) X(4) X(5) X(6) X(7) X(8) X(9) X(10) X(11) X(12) X(13) X(14) X(15) \
  X(16) X(17) X(18) X(19) X(20) X(21) X(22) X(23) X(24) X(25) X(26) X(27) X(28) X(29) X(30) X(31)
#define CMP(P)                                                                            \
  HOP(p128_##P, uint32_t, _mm_cmp_ph_mask(A128H, B128H, P))                               \
  HOP(p128m_##P, uint32_t, _mm_mask_cmp_ph_mask(M8, A128H, B128H, P))                     \
  HOP(p256_##P, uint32_t, _mm256_cmp_ph_mask(A256H, B256H, P))                            \
  HOP(p256m_##P, uint32_t, _mm256_mask_cmp_ph_mask(M16, A256H, B256H, P))                 \
  HOP(p512_##P, uint32_t, _mm512_cmp_ph_mask(A512H, B512H, P))                            \
  HOP(p512m_##P, uint32_t, _mm512_mask_cmp_round_ph_mask(M32, A512H, B512H, P, SAE))      \
  HOP(sh_##P, uint32_t, _mm_cmp_sh_mask(A128H, B128H, P))                                 \
  HOP(shm_##P, uint32_t, _mm_mask_cmp_round_sh_mask(M8, A128H, B128H, P, SAE))            \
  HOP(comi_##P, int, _mm_comi_sh(A128H, B128H, P))                                        \
  HOP(comir_##P, int, _mm_comi_round_sh(A128H, B128H, P, SAE))
P32(CMP)
#define COMI(N)                                                                           \
  HOP(comi##N, int, _mm_comi##N##_sh(A128H, B128H))                                       \
  HOP(ucomi##N, int, _mm_ucomi##N##_sh(A128H, B128H))
COMI(eq) COMI(lt) COMI(le) COMI(gt) COMI(ge) COMI(neq)

#define FPC(I)                                                                            \
  HOP(c512_##I, uint32_t, _mm512_fpclass_ph_mask(A512H, I))                               \
  HOP(c512m_##I, uint32_t, _mm512_mask_fpclass_ph_mask(M32, A512H, I))                    \
  HOP(c256_##I, uint32_t, _mm256_fpclass_ph_mask(A256H, I))                               \
  HOP(c128m_##I, uint32_t, _mm_mask_fpclass_ph_mask(M8, A128H, I))                        \
  HOP(csh_##I, uint32_t, _mm_fpclass_sh_mask(A128H, I))                                   \
  HOP(cshm_##I, uint32_t, _mm_mask_fpclass_sh_mask(M8, A128H, I))
#define I16(X, h) X(0x##h##0) X(0x##h##1) X(0x##h##2) X(0x##h##3) X(0x##h##4) X(0x##h##5) X(0x##h##6) \
  X(0x##h##7) X(0x##h##8) X(0x##h##9) X(0x##h##a) X(0x##h##b) X(0x##h##c) X(0x##h##d) X(0x##h##e) X(0x##h##f)
#define I256(X) I16(X, 0) I16(X, 1) I16(X, 2) I16(X, 3) I16(X, 4) I16(X, 5) I16(X, 6) I16(X, 7) \
  I16(X, 8) I16(X, 9) I16(X, a) I16(X, b) I16(X, c) I16(X, d) I16(X, e) I16(X, f)
I256(FPC)

struct e { const char *n; hf f; int lanes; };
#define E(n, l) {#n, n, l},
#define EC(P) E(p128_##P, 8) E(p128m_##P, 8) E(p256_##P, 16) E(p256m_##P, 16) E(p512_##P, 32) \
  E(p512m_##P, 32) E(sh_##P, 1) E(shm_##P, 1) E(comi_##P, 1) E(comir_##P, 1)
#define EF(N) E(comi##N, 1) E(ucomi##N, 1)
static const struct e cmp[] = {P32(EC) EF(eq) EF(lt) EF(le) EF(gt) EF(ge) EF(neq)};
#define EP(I) E(c512_##I, 32) E(c512m_##I, 32) E(c256_##I, 16) E(c128m_##I, 8) E(csh_##I, 1) E(cshm_##I, 1)
static const struct e cls[] = {I256(EP)};

static uint16_t partner(uint32_t x, uint32_t k) {
  switch (k) {
  case 0: return (uint16_t)x;
  case 1: return (uint16_t)(x ^ 0x8000);
  case 2: return (uint16_t)(x + 1);
  case 3: return (uint16_t)(x - 1);
  default: return half_edge[(x / 32 + k + (x & 31)) % COUNTOF(half_edge)];
  }
}

int main(void) {
  H a, c;
  // compares: a walks every half; b is chosen by the block
  for (unsigned k = 0; k < COUNTOF(cmp); k++)
    for (int m = 0; m < NCSR; m += 4) { // nearest, then FTZ and DAZ (which FP16 ignores)
      const struct e *op = &cmp[k];
      uint64_t h = SEED;
      uint32_t lanes = op->lanes;
      // forms under 32 lanes see a part of the values; which part depends on the predicate
      uint32_t stride = lanes >= 16 ? lanes : lanes == 8 ? 8 * 5 : 61;
      for (uint32_t x = k % lanes, it = 0; x < 0x10000; x += stride, it++) {
        for (int i = 0; i < 32; i++) {
          a.h[i] = (uint16_t)(x + i);
          c.h[i] = partner(x + i, (it + i / 8) % 9);
        }
        h = call1(h, op->f, &a, &c, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", op->n, csr_name[m], (unsigned long long)h);
    }
  // fpclass: every value with every immediate (512 bits), with DAZ off and on
  for (unsigned k = 0; k < COUNTOF(cls); k++)
    for (int m = 0; m < NCSR; m += 4) {
      const struct e *op = &cls[k];
      uint64_t h = SEED;
      uint32_t lanes = op->lanes;
      uint32_t stride = lanes == 32 ? 32 : lanes == 1 ? 251 : lanes * 37;
      for (uint32_t x = k % 7, it = 0; x < 0x10000; x += stride, it++) {
        for (int i = 0; i < 32; i++)
          a.h[i] = (uint16_t)(x + i);
        h = call1(h, op->f, &a, &a, mask_of(it), m);
      }
      printf("%s-%s %016llx\n", op->n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
