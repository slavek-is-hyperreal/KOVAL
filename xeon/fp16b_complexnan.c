// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: 0 * infinity with a NaN addend inside the complex operations, where Intel
// SDE 10.17 is wrong. Expected values from the SDM: the two fused steps of VF[C]MADDCPH, and
// its table of NaN rules, by which the NaN addend wins (as on processors, see
// float512_fmaspecial.c). The signs of the second step do not change any of these results.
// Runs without an emulator: the lowered program uses no FP16.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

struct k { uint16_t a[2], b[2], c[2], madd[2], mul[2]; };
static const struct k cases[] = {
    // 0 * inf in the first step, the addend a NaN; without an addend the default NaN
    {{0x0000, 0x3C00}, {0x7C00, 0x3C00}, {0x7E01, 0x4000}, {0x7E01, 0x7C00}, {0xFE00, 0x7C00}},
    // 0 * inf in the second step, the running sum a NaN (from c)
    {{0x3C00, 0x0000}, {0x3C00, 0x7C00}, {0x7E05, 0x7E06}, {0x7E05, 0x7E06}, {0xFE00, 0x7C00}},
    // 0 * inf in the second step, the running sum a NaN (from a)
    {{0x7E07, 0x0000}, {0x3C00, 0x7C00}, {0x4000, 0x4000}, {0x7E07, 0x7E07}, {0x7E07, 0x7E07}},
    // a signalling addend is quieted
    {{0x0000, 0x3C00}, {0x7C00, 0x3C00}, {0x7D01, 0x4000}, {0x7F01, 0x7C00}, {0xFE00, 0x7C00}},
};

static int bad;
static void is(const char *n, unsigned i, const uint16_t *got, const uint16_t *want) {
  if (got[0] != want[0] || got[1] != want[1]) {
    printf("%s case %u: %04x %04x, expected %04x %04x\n", n, i, got[0], got[1], want[0], want[1]);
    bad = 1;
  }
}
#define IN(t, p) (*(const volatile t *)(p))
int main(void) {
  for (unsigned i = 0; i < sizeof cases / sizeof *cases; i++) {
    uint16_t a[32], b[32], c[32], r[32];
    for (int j = 0; j < 32; j += 2) {
      memcpy(a + j, cases[i].a, 4);
      memcpy(b + j, cases[i].b, 4);
      memcpy(c + j, cases[i].c, 4);
    }
#define RUN(n, type, want, expr)                                                          \
  do {                                                                                    \
    type v = expr;                                                                        \
    memcpy(r, &v, sizeof v);                                                              \
    is(n, i, r, cases[i].want);                                                           \
  } while (0)
#define A(t) IN(t, a)
#define B(t) IN(t, b)
#define C(t) IN(t, c)
    RUN("fmadd_pch", __m128h, madd, _mm_fmadd_pch(A(__m128h), B(__m128h), C(__m128h)));
    RUN("fcmadd_pch", __m512h, madd, _mm512_fcmadd_pch(A(__m512h), B(__m512h), C(__m512h)));
    RUN("fmadd_sch", __m128h, madd, _mm_fmadd_sch(A(__m128h), B(__m128h), C(__m128h)));
    RUN("fcmadd_round_sch", __m128h, madd,
        _mm_fcmadd_round_sch(A(__m128h), B(__m128h), C(__m128h), _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC));
    // for the products the NaN of case 1 and 2 does not exist: c is not an operand
    if (i != 1) {
      RUN("fmul_pch", __m256h, mul, _mm256_fmul_pch(A(__m256h), B(__m256h)));
      RUN("fcmul_sch", __m128h, mul, _mm_fcmul_sch(A(__m128h), B(__m128h)));
    }
  }
  puts(bad ? "FAILED" : "ok");
  return bad;
}
