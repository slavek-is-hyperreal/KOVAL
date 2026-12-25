// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Driver of sse3avx_mmx.ll: prints "<name> <hash>" for each function, over the same operands.
#include "equiv_common.h"

#define OPS(M) M(abs8) M(abs16) M(abs32) M(haddw) M(haddd) M(haddsw) M(hsubw) M(hsubd) M(hsubsw) M(maddubs) M(mulhrs) M(shufb) M(signb) M(signw) M(signd) M(alignr0) M(alignr3) M(alignr7) M(alignr8) M(alignr11) M(alignr15) M(alignr16) M(alignr200)
#define DECL(n) void mm_##n(const void *, const void *, void *);
OPS(DECL)

static void mmx_fill(uint16_t *x) {
  static const uint16_t E[] = {0, 1, 0x7f, 0x80, 0xff, 0x100, 0x7fff, 0x8000, 0x8001, 0xffff, 0x7f80, 0x807f};
  for (int i = 0; i < 4; i++) {
    uint64_t r = rnd();
    x[i] = r & 1 ? E[(r >> 8) % 12] : (uint16_t)(r >> 16);
  }
}
static void run(const char *name, void (*f)(const void *, const void *, void *)) {
  uint64_t h = 0xcbf29ce484222325ull;
  rng_state = 0x3317;
  for (int i = 0; i < 4000; i++) {
    uint16_t a[4], b[4], o[4];
    mmx_fill(a);
    mmx_fill(b);
    f(a, b, o);
    __builtin_ia32_emms();
    for (int k = 0; k < 4; k++)
      h = fnv_byte(fnv_byte(h, (uint8_t)o[k]), (uint8_t)(o[k] >> 8));
  }
  printf("%s %08x%08x\n", name, (uint32_t)(h >> 32), (uint32_t)h);
}
int main(void) {
#define RUN(n) run(#n, mm_##n);
  OPS(RUN)
  return 0;
}
