// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// One tile state across object files and across a shared library: PART_A configures and loads, PART_B
// multiplies and stores, MAIN calls them.
#include "amx_ops.h"

void part_load(int seed);
void part_product(unsigned char *out);

#ifdef PART_A
void part_load(int seed) {
  static unsigned char cfg[64], a[1024], b[1024];
  int rows[8] = {16, 16, 16, 0, 0, 0, 0, 0}, colsb[8] = {64, 64, 64, 0, 0, 0, 0, 0};
  for (int i = 0; i < 1024; i++) {
    a[i] = (unsigned char)(i * 7 + seed);
    b[i] = (unsigned char)(i * 13 + 5 * seed);
  }
  config(cfg, rows, colsb, 0);
  ldcfg(cfg);
  load(1, a, 64);
  load(2, b, 64);
  zero(0);
}
#endif
#ifdef PART_B
void part_product(unsigned char *out) {
  dp(2, 0);
  store(0, out, 64);
}
#endif
#ifdef MAIN
int main(void) {
  amx_permission();
  static unsigned char out[1024];
  for (int s = 0; s < 4; s++) {
    part_load(s);
    part_product(out);
    uint64_t h = 0;
    for (int i = 0; i < 1024; i++)
      h = fnv_byte(h, out[i]);
    printf("multi%d %08x%08x\n", s, (unsigned)(h >> 32), (unsigned)h);
  }
  release();
  return 0;
}
#endif
