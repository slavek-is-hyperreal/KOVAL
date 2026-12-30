// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The complex products (TCMMRLFP16PS, TCMMIMFP16PS) against Intel SDE, on the data of amx_fp.c. -DNANBITS as
// there.
#define main amx_fp_main
#include "amx_fp.c"
#undef main

static void cmm(int imag, unsigned d) {
  if (imag && !d) _tile_cmmimfp16ps(0, 1, 2);
  else if (imag) _tile_cmmimfp16ps(5, 6, 7);
  else if (!d) _tile_cmmrlfp16ps(0, 1, 2);
  else _tile_cmmrlfp16ps(5, 6, 7);
}
__attribute__((noinline)) static void value_cmm(int imag, int m, int k, int n) {
  __tile1024i a = {(unsigned short)m, (unsigned short)(4 * k)}, b = {(unsigned short)k, (unsigned short)(4 * n)},
              c = {(unsigned short)m, (unsigned short)(4 * n)};
  __tile_loadd(&a, A, 64);
  __tile_loadd(&b, B, 64);
  __tile_loadd(&c, Cin, 64);
  if (imag)
    __tile_cmmimfp16ps(&c, a, b);
  else
    __tile_cmmrlfp16ps(&c, a, b);
  __tile_stored(out, 64, c);
}
static uint64_t test_cmm(int imag) {
  uint64_t h = 0;
  for (int k = 1; k <= 16; k++)
    for (int n = 1; n <= 16; n++)
      for (int kind = 0; kind < KINDS; kind++) {
        int m = (kind & 1) ? 16 : pick(1, 16), d = (int)(rnd() & 1) * 5;
        fill(1, kind);
        setup(d, m, k, n);
        load(d, Cin, 64);
        load(d + 1, A, 64);
        load(d + 2, B, 64);
        cmm(imag, d);
        cmm(1 - imag, d);
        memset(out, 0, sizeof out);
        store(d, out, 64);
        h = result(h);
      }
  release();
  for (int i = 0; i < 400; i++) {
    int m = pick(1, 16), k = pick(1, 16), n = pick(1, 16);
    fill(1, i % KINDS);
    memset(out, 0, sizeof out);
    value_cmm(imag, m, k, n);
    h = result(h);
  }
  release();
  return h;
}

int main(void) {
  amx_permission();
  line("tcmmrlfp16ps", test_cmm(0));
  line("tcmmimfp16ps", test_cmm(1));
  return 0;
}
