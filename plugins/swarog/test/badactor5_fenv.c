// Finding 5.6, for looking only: static rounding of a constrained intrinsic against MXCSR (see docs/stage5c-fp16b.md).
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
#pragma STDC FENV_ROUND FE_UPWARD
__attribute__((noinline)) _Float16 add_up(_Float16 a, _Float16 b) { return a + b; }
__attribute__((noinline)) float addf(float a, float b) { return a + b; }
int main(void) {
  unsigned short a = 0x3C00, b = 1, r; _Float16 x, y, z; memcpy(&x, &a, 2); memcpy(&y, &b, 2);
  z = add_up(x, y); memcpy(&r, &z, 2);
  printf("half %04x float %a csr %04x\n", r, addf(1, 0x1p-60f), _mm_getcsr());
  return 0;
}
