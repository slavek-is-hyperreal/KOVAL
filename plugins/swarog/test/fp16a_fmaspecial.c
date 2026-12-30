// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16a: special values (0 * infinity + NaN among them) through the fused forms that
// float512_fmaspecial.c does not run. The packed forms of the current direction are compared there
// with the table of real processors; here every other form is compared with them: embedded rounding
// with the current direction under the same MXCSR.RC, fmaddsub and fmsubadd lane by lane with fmadd
// and fmsub, the scalar and masked forms. Needs no SDE. Exit status 1: a form differs.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
static const uint16_t S[] = {0x0000, 0x8000, 0x0001, 0x8001, 0x03FF, 0x0400, 0x3C00, 0xBC00, 0x7BFF,
                             0xFBFF, 0x7C00, 0xFC00, 0x7E00, 0xFE00, 0x7E11, 0xFE22, 0x7C33, 0xFC44};
#define N (sizeof S / sizeof *S)
typedef union { uint16_t u[32]; __m512h z; __m256h y; __m128h x; } H;
static int bad;
static void same(const char *what, int rc, const H *got, const H *want, int lanes, const H *a, const H *b, const H *c) {
  for (int e = 0; e < lanes; e++)
    if (got->u[e] != want->u[e] && bad++ < 10)
      printf("%s rc=%d lane %d a=%04x b=%04x c=%04x: %04x, expected %04x\n", what, rc, e, a->u[e], b->u[e], c->u[e],
             got->u[e], want->u[e]);
}
#define ROUNDED(name, expr8, expr9, expr10, expr11)                                                  \
  __attribute__((noinline)) static __m512h name(int rc, __m512h x, __m512h y, __m512h z) {           \
    switch (rc) {                                                                                    \
    case 0: return expr8;                                                                            \
    case 1: return expr9;                                                                            \
    case 2: return expr10;                                                                           \
    default: return expr11;                                                                          \
    }                                                                                                \
  }
#define R4(name, fn) ROUNDED(name, fn(x, y, z, 8), fn(x, y, z, 9), fn(x, y, z, 10), fn(x, y, z, 11))
R4(add_r, _mm512_fmadd_round_ph)
R4(sub_r, _mm512_fmsub_round_ph)
R4(as_r, _mm512_fmaddsub_round_ph)
R4(sa_r, _mm512_fmsubadd_round_ph)

int main(void) {
  for (int rc = 0; rc < 4; rc++)
    for (unsigned first = 0; first < N * N * N; first += 32) {
      volatile H va, vb, vc;
      for (int e = 0; e < 32; e++) {
        // each triple comes into an even and into an odd lane
        unsigned t = (first + e + (first / 32) % 2) % (N * N * N);
        va.u[e] = S[t / (N * N)], vb.u[e] = S[t / N % N], vc.u[e] = S[t % N];
      }
      H a = va, b = vb, c = vc, add, sub, got, want;
      _mm_setcsr(0x1F80 | rc << 13);
      add.z = _mm512_fmadd_ph(a.z, b.z, c.z);
      sub.z = _mm512_fmsub_ph(a.z, b.z, c.z);
      // embedded rounding, whatever MXCSR.RC says
      _mm_setcsr(0x1F80 | ((rc + 1) & 3) << 13);
      got.z = add_r(rc, a.z, b.z, c.z), same("fmadd_round", rc, &got, &add, 32, &a, &b, &c);
      got.z = sub_r(rc, a.z, b.z, c.z), same("fmsub_round", rc, &got, &sub, 32, &a, &b, &c);
      for (int e = 0; e < 32; e++)
        want.u[e] = e & 1 ? add.u[e] : sub.u[e];
      got.z = as_r(rc, a.z, b.z, c.z), same("fmaddsub_round", rc, &got, &want, 32, &a, &b, &c);
      _mm_setcsr(0x1F80 | rc << 13);
      got.z = _mm512_fmaddsub_ph(a.z, b.z, c.z), same("fmaddsub", rc, &got, &want, 32, &a, &b, &c);
      got.y = _mm256_fmaddsub_ph(a.y, b.y, c.y), same("fmaddsub256", rc, &got, &want, 16, &a, &b, &c);
      got.x = _mm_fmaddsub_ph(a.x, b.x, c.x), same("fmaddsub128", rc, &got, &want, 8, &a, &b, &c);
      for (int e = 0; e < 32; e++)
        want.u[e] = e & 1 ? sub.u[e] : add.u[e];
      got.z = _mm512_fmsubadd_ph(a.z, b.z, c.z), same("fmsubadd", rc, &got, &want, 32, &a, &b, &c);
      _mm_setcsr(0x1F80 | ((rc + 1) & 3) << 13);
      got.z = sa_r(rc, a.z, b.z, c.z), same("fmsubadd_round", rc, &got, &want, 32, &a, &b, &c);
      _mm_setcsr(0x1F80 | rc << 13);
      got.x = _mm_fmadd_sh(a.x, b.x, c.x), same("fmadd_sh", rc, &got, &add, 1, &a, &b, &c);
      got.x = _mm_fmsub_sh(a.x, b.x, c.x), same("fmsub_sh", rc, &got, &sub, 1, &a, &b, &c);
      for (int e = 0; e < 32; e++)
        want.u[e] = e & 1 ? a.u[e] : add.u[e];
      got.z = _mm512_mask_fmadd_ph(a.z, 0x55555555, b.z, c.z), same("mask_fmadd", rc, &got, &want, 32, &a, &b, &c);
      for (int e = 0; e < 32; e++)
        want.u[e] = e & 1 ? c.u[e] : sub.u[e];
      got.z = _mm512_mask3_fmsub_ph(a.z, b.z, c.z, 0x55555555), same("mask3_fmsub", rc, &got, &want, 32, &a, &b, &c);
      _mm_setcsr(0x1F80);
    }
  printf("fmaspecial: %d differences\n", bad);
  return bad != 0;
}
