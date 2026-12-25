// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.3: optimized IR of a conditional copy of __bf16 values holds llvm.masked.load.v8bf16 or
// llvm.masked.store.v8bf16. Rewriting bfloat to half loses the identity of such an intrinsic: LLVM 18 and 19
// stop with "not valid IR: immarg attribute only applies to intrinsics", LLVM 23 leaves an undefined symbol.
// Built twice: to bitcode for AVX-512, then with SWARog from the bitcode. Exit 0: the copy is right.
#include <stdio.h>
#include <string.h>
__attribute__((noinline)) void copy_if(__bf16 *restrict d, const __bf16 *restrict s, const int *restrict k, int n) {
  for (int i = 0; i < n; i++)
    if (k[i]) d[i] = s[i];
}
int main(void) {
  __bf16 d[70], s[70];
  int k[70], bad = 0;
  for (int i = 0; i < 70; i++) {
    unsigned short a = i, b = 1000 + i;
    memcpy(&d[i], &a, 2); memcpy(&s[i], &b, 2);
    k[i] = i % 3 == 0;
  }
  copy_if(d, s, k, 70);
  for (int i = 0; i < 70; i++) {
    unsigned short g;
    memcpy(&g, &d[i], 2);
    bad |= g != (i % 3 ? i : 1000 + i);
  }
  return bad;
}
