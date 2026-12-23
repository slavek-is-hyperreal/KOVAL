// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Which side is right when a processor and Intel SDE disagree on a packed FP16 fused multiply-add? Compares the
// instruction, element by element, with the exact result computed in software (113-bit product and sum, rounded once,
// to nearest) and prints the first differences. Elements with a NaN operand are counted apart.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
static uint64_t s = 0x9E3779B97F4A7C15ull;
static uint64_t rnd(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
typedef union { uint16_t u[32]; __m512h z; __m256h y[2]; } H;
static int isnan16(uint16_t x) { return (x & 0x7FFF) > 0x7C00; }
static uint16_t exact(uint16_t a, uint16_t b, uint16_t c, int neg) {
  _Float16 x, y, w; memcpy(&x, &a, 2); memcpy(&y, &b, 2); memcpy(&w, &c, 2);
  if (neg) { x = -x; w = -w; }
  __float128 e = (__float128)x * (__float128)y + (__float128)w;
  _Float16 r = (_Float16)e; uint16_t o; memcpy(&o, &r, 2);
  return o;
}
int main(void) {
  static const char *n[] = {"fmadd zmm", "fnmsub zmm", "fmadd ymm"};
  int failed = 0;
  for (int k = 0; k < 3; k++) {
    long values = 0, bad = 0, nan = 0, nanbad = 0;
    for (int it = 0; it < 200000; it++) {
      H a, b, c, o;
      for (int i = 0; i < 32; i++) {
        a.u[i] = (uint16_t)rnd(); b.u[i] = (uint16_t)rnd(); c.u[i] = (uint16_t)rnd();
        if (it & 1) // c close to -a*b
          c.u[i] = (uint16_t)(((a.u[i] & 0x7FFF) + (b.u[i] & 0x7FFF) - 0x3C00 + (int)(rnd() % 5) - 2) & 0x7FFF) | (uint16_t)(~(a.u[i] ^ b.u[i]) & 0x8000);
      }
      if (k == 0) o.z = _mm512_fmadd_ph(a.z, b.z, c.z);
      else if (k == 1) o.z = _mm512_fnmsub_ph(a.z, b.z, c.z);
      else for (int j = 0; j < 2; j++) o.y[j] = _mm256_fmadd_ph(a.y[j], b.y[j], c.y[j]);
      for (int i = 0; i < 32; i++) {
        uint16_t e = exact(a.u[i], b.u[i], c.u[i], k == 1);
        if (isnan16(a.u[i]) || isnan16(b.u[i]) || isnan16(c.u[i])) { // the first NaN of a, b, c, quieted
          uint16_t w = isnan16(a.u[i]) ? a.u[i] : isnan16(b.u[i]) ? b.u[i] : c.u[i];
          nan++; if (o.u[i] != (w | 0x200)) { if (nanbad++ < 6) printf("  %s NaN: a=%04x b=%04x c=%04x -> %04x, first operand's would be %04x\n", n[k], a.u[i], b.u[i], c.u[i], o.u[i], w | 0x200); }
          continue;
        }
        values++;
        if (o.u[i] != e && !(isnan16(e) && isnan16(o.u[i]))) { if (bad++ < 12) printf("  %s: element %d a=%04x b=%04x c=%04x -> %04x, exact %04x\n", n[k], i, a.u[i], b.u[i], c.u[i], o.u[i], e); }
      }
    }
    printf("%s: %ld of %ld values differ from the exact result; %ld of %ld with a NaN operand return another one than the first\n", n[k], bad, values, nanbad, nan);
    failed |= bad != 0;
  }
  return failed;
}
