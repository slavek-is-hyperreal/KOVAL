// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// All triples of special FP16 values through the four packed fused multiply-adds, as text. The expected table is the one
// of real processors (Xeon 6973P-C and 6975P-C, 2026-12-23); its md5 is in groups/float512.sh.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
static const uint16_t V[] = {0x0000, 0x8000, 0x0001, 0x8001, 0x03FF, 0x0400, 0x3C00, 0xBC00, 0x7BFF, 0xFBFF, 0x7C00, 0xFC00, 0x7E00, 0xFE00, 0x7E11, 0xFE22, 0x7C33, 0xFC44};
#define N (sizeof V / sizeof *V)
typedef union { uint16_t u[32]; __m512h z; } H;
int main(void) {
  static const char *n[] = {"fmadd", "fmsub", "fnmadd", "fnmsub"};
  for (int k = 0; k < 4; k++) for (unsigned i = 0; i < N; i++) for (unsigned j = 0; j < N; j++) for (unsigned l = 0; l < N; l++) {
    volatile H a, b, c; H o;
    for (int e = 0; e < 32; e++) a.u[e] = V[i], b.u[e] = V[j], c.u[e] = V[l];
    o.z = k == 0 ? _mm512_fmadd_ph(a.z, b.z, c.z) : k == 1 ? _mm512_fmsub_ph(a.z, b.z, c.z) : k == 2 ? _mm512_fnmadd_ph(a.z, b.z, c.z) : _mm512_fnmsub_ph(a.z, b.z, c.z);
    printf("%s a=%04x b=%04x c=%04x -> %04x\n", n[k], V[i], V[j], V[l], o.u[0]);
  }
  return 0;
}
