// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// FP16 fused multiply-add (llvm.fma / llvm.fmuladd on half) under every MXCSR mode.
#include "float512_common.h"
typedef union { uint16_t u[32]; __m512h z; __m256h y; __m128h x; } H;
#define OP(name, type, expr)                                                                   \
  __attribute__((noinline)) static void name(const H *a, const H *b, const H *c, H *o) {      \
    type x = *(const volatile type *)a, y = *(const volatile type *)b, w = *(const volatile type *)c; \
    type r = expr;                                                                             \
    memcpy(o, &r, sizeof r);                                                                   \
  }
OP(fmadd512, __m512h, _mm512_fmadd_ph(x, y, w))
OP(fmsub512, __m512h, _mm512_fmsub_ph(x, y, w))
OP(fnmadd512, __m512h, _mm512_fnmadd_ph(x, y, w))
OP(fnmsub512, __m512h, _mm512_fnmsub_ph(x, y, w))
OP(fmadd256, __m256h, _mm256_fmadd_ph(x, y, w))
OP(fmadd128, __m128h, _mm_fmadd_ph(x, y, w))
OP(fmadd_sh, __m128h, _mm_fmadd_sh(x, y, w))
OP(fnmsub_sh, __m128h, _mm_fnmsub_sh(x, y, w))
typedef void (*F)(const H *, const H *, const H *, H *);
static const struct { const char *n; F f; } ops[] = {
    {"fmadd512", fmadd512}, {"fmsub512", fmsub512}, {"fnmadd512", fnmadd512}, {"fnmsub512", fnmsub512},
    {"fmadd256", fmadd256}, {"fmadd128", fmadd128}, {"fmadd_sh", fmadd_sh}, {"fnmsub_sh", fnmsub_sh}};
int main(void) {
  for (unsigned k = 0; k < COUNTOF(ops); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x9E3779B97F4A7C15ull + k;
      for (int it = 0; it < 1500; it++) {
        H a, b, c, o;
        memset(&o, 0, sizeof o);
        fill16(a.u, 32); fill16(b.u, 32); fill16(c.u, 32);
        if (it & 1) // c close to -a*b: cancellation
          for (int i = 0; i < 32; i++)
            c.u[i] = (uint16_t)(((a.u[i] & 0x7FFF) + (b.u[i] & 0x7FFF) - 0x3C00 + (int)(rnd() % 5) - 2) & 0x7FFF) |
                     (uint16_t)(~(a.u[i] ^ b.u[i]) & 0x8000);
        // scalar forms: which of two NaN factors comes out depends on the operand order the
        // compiler picks for the instruction (vfmadd213sh with a and b swapped is the same
        // operation), so the native builds do not agree on it: not tested
        if (k >= 6 && (a.u[0] & 0x7FFF) > 0x7C00 && (b.u[0] & 0x7FFF) > 0x7C00)
          b.u[0] = 0x3C00;
        // 0 * infinity + NaN: an emulating SDE 10.17 and the processors return different NaNs; float512_fmaspecial.c
        // has these with the results of real processors
        for (int i = 0; i < 32; i++) {
          unsigned x = a.u[i] & 0x7FFF, y = b.u[i] & 0x7FFF;
          if ((c.u[i] & 0x7FFF) > 0x7C00 && ((x == 0 && y == 0x7C00) || (x == 0x7C00 && y == 0)))
            c.u[i] = 0x3C00;
        }
        _mm_setcsr(csr_of[m]);
        ops[k].f(&a, &b, &c, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, sizeof o);
      }
      printf("%s-%s %016llx\n", ops[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
