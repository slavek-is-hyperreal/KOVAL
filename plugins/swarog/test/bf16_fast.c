// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// -ffast-math and the bf16 numbers 0x7c00 to 0x7f7f (2^121 and above): ordinary values as
// bfloat, an infinity or a NaN if read as half. SWARog writes bfloat as half on a target
// without bf16 hardware, so the no-NaN and no-infinity promises of -ffast-math must not
// stay on values it only moves (arguments, returns, blends, loops). The exponent test on an
// argument is where a kept promise shows: "never an infinity or a NaN" makes it false.
#include "bf16_common.h"

typedef __bf16 V8 __attribute__((vector_size(16)));
// group bf16's mutation 202 builds them as external functions: only there half is in a signature
#ifndef LINK
#define LINK static
#endif
NI LINK __bf16 pass(__bf16 a, int k, __bf16 b) { return k ? a : b; }
NI LINK V8 vpass(V8 a, int k, V8 b) { return k ? a : b; }
NI LINK __bf16 last(const __bf16 *p, int n, int k) {
  __bf16 r = p[0];
  for (int i = 1; i < n; i++)
    if ((k >> i) & 1) r = p[i];
  return r;
}

NI LINK int top(__bf16 a) {
  uint16_t u;
  memcpy(&u, &a, 2);
  return (u & 0x7c00) == 0x7c00;
}

int main(void) {
  uint64_t h = H0;
  for (int i = 0; i < 4 * ITERS; i++) {
    __bf16 p[8], q[8];
    for (int k = 0; k < 8; k++) {
      uint16_t u = (uint16_t)(0x7c00 + rnd() % 0x380) | (uint16_t)(rnd() & 0x8000);
      uint16_t w = (uint16_t)(0x7c00 + rnd() % 0x380);
      memcpy(&p[k], &u, 2); memcpy(&q[k], &w, 2);
    }
    int k = (int)(rnd() & 255);
    V8 a, b;
    memcpy(&a, p, 16); memcpy(&b, q, 16);
    HASH(h, top(p[2]));
    HASH(h, pass(p[0], k & 1, q[1])); HASH(h, vpass(a, k & 2, b)); HASH(h, last(p, 8, k));
  }
  put("bf16_fast", h);
  return 0;
}
