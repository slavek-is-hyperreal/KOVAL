// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.8: integer tests on the bits of a __bf16 (is it zero, is it small). After bfloat became half the
// optimizer writes them as compares and class tests of half, and the function still promises "no NaN, no
// infinity" (-ffinite-math-only, -ffast-math) or "denormals are zero" (-fdenormal-fp-math), which was said of
// the bf16 value. LLVM 19: 0x7c01 (2^121) is a NaN as a half, and (bits & 0x7fff) == 0 becomes true for it.
// LLVM 23: 0x0080 to 0x03ff (normal bf16 numbers) are denormal halves and (bits & 0x7c00) == 0 becomes false.
// Exit 0: every finite bf16 number gets the answer of the integer expression.
#include <stdio.h>
#include <string.h>
typedef unsigned short u16;
#define NI __attribute__((noinline))
static u16 bits(__bf16 b) { u16 r; memcpy(&r, &b, 2); return r; }
static __bf16 val(u16 b) { __bf16 r; memcpy(&r, &b, 2); return r; }
NI static int is_zero(__bf16 x) { return (bits(x) & 0x7fff) == 0; }
NI static int equals(__bf16 x) { return bits(x) == 0x7c00; }
NI static int is_small(__bf16 x) { return (bits(x) & 0x7c00) == 0; }

int main(void) {
  int bad[3] = {0};
  for (unsigned i = 0; i < 65536; i++) {
    if ((i & 0x7fff) >= 0x7f80) continue; // finite numbers only
    __bf16 x = val((u16)i);
    int got[3] = {is_zero(x), equals(x), is_small(x)}, want[3] = {i % 32768 == 0, i == 31744, i % 32768 < 1024};
    for (int k = 0; k < 3; k++)
      if (got[k] != want[k] && !bad[k]++) printf("test %d of %04x: got %d, expected %d\n", k, i, got[k], want[k]);
  }
  printf("wrong answers: %d\n", bad[0] + bad[1] + bad[2]);
  return bad[0] || bad[1] || bad[2];
}
