// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Every lane of wide_chunks.ll holds a different value, so a lane joined in the wrong place,
// or left undefined, is seen. The expected values come from integer and libm scalar code.
#include <math.h>
#include <stdio.h>
void w_fpext16(const unsigned short *a, float *o);
void w_add32(const unsigned short *a, const unsigned short *b, unsigned short *o);
void w_floor16(const float *a, float *o);
void w_floor8d(const double *a, double *o);

static int bad;
static void eq(const char *what, int lane, double got, double want) {
  if (got != want) {
    printf("%s lane %d: %g, expected %g\n", what, lane, got, want);
    bad = 1;
  }
}
int main(void) {
  unsigned short h[32], one[32], r[32];
  float e[16], f[16], ff[16];
  double d[8], fd[8];
  // half 0x4c00 is 16.0; up to 32 one step is 1/64, so lane i holds 16 + i/4 (always below 32)
  for (int i = 0; i < 32; i++) h[i] = 0x4c00 + 16 * i, one[i] = 0x3c00;
  for (int i = 0; i < 16; i++) f[i] = (float)(i - 8) * 1.25f + 0.5f;
  for (int i = 0; i < 8; i++) d[i] = (i - 4) * 1.75 + 0.5;
  w_fpext16(h, e);
  for (int i = 0; i < 16; i++) eq("fpext half", i, e[i], 16 + i / 4.0);
  w_add32(h, one, r);
  for (int i = 0; i < 32; i++) eq("fadd half", i, r[i], h[i] + 64);
  w_floor16(f, ff);
  for (int i = 0; i < 16; i++) eq("floor float", i, ff[i], floor(f[i]));
  w_floor8d(d, fd);
  for (int i = 0; i < 8; i++) eq("floor double", i, fd[i], floor(d[i]));
  return bad;
}
