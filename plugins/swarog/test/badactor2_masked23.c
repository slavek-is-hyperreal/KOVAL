// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.3 from plain C: the masked load and store builtins of clang 23 on bf16 vectors. The object keeps an
// undefined symbol llvm.masked.load.v8bf16.p0. Exit 0: linked and right.
#include <string.h>
typedef __bf16 V __attribute__((ext_vector_type(8)));
typedef _Bool M __attribute__((ext_vector_type(8)));
__attribute__((noinline)) void move(M m, __bf16 *d, const __bf16 *s) { __builtin_masked_store(m, __builtin_masked_load(m, (__bf16 *)s), d); }
int main(void) {
  __bf16 s[8], d[8];
  unsigned short r[8];
  for (int i = 0; i < 8; i++) { s[i] = (__bf16)(float)(i + 1); d[i] = 0; }
  M m = {1, 0, 1, 0, 1, 0, 1, 0};
  move(m, d, s);
  memcpy(r, d, 16);
  for (int i = 0; i < 8; i++)
    if ((float)d[i] != (i % 2 ? 0 : i + 1)) return 1;
  return 0;
}
