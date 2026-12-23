// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// One __tile value as two or all three operands. C allows it; hardware code faults there if the compiler puts
// both operands in one tile (equal tiles are #UD), so SDE is no oracle. The software computes the sum: the
// reference is the same data in separate values.
#include "amx_ops.h"
#define NI __attribute__((noinline))
static unsigned char x[1024], y[1024], z[1024], r1[1024], r2[1024];

NI static void same_ab(void) {
  __tile1024i a = {16, 64}, c = {16, 64};
  __tile_loadd(&a, x, 64);
  __tile_loadd(&c, z, 64);
  __tile_dpbssd(&c, a, a);
  __tile_stored(r1, 64, c);
}
NI static void separate_ab(void) {
  __tile1024i a = {16, 64}, b = {16, 64}, c = {16, 64};
  __tile_loadd(&a, x, 64);
  __tile_loadd(&b, y, 64);
  __tile_loadd(&c, z, 64);
  __tile_dpbssd(&c, a, b);
  __tile_stored(r2, 64, c);
}
NI static void same_all(void) {
  __tile1024i c = {16, 64};
  __tile_loadd(&c, x, 64);
  __tile_dpbsud(&c, c, c);
  __tile_stored(r1, 64, c);
}
NI static void separate_all(void) {
  __tile1024i a = {16, 64}, b = {16, 64}, c = {16, 64};
  __tile_loadd(&a, x, 64);
  __tile_loadd(&b, y, 64);
  __tile_loadd(&c, z, 64);
  __tile_dpbsud(&c, a, b);
  __tile_stored(r2, 64, c);
}
// a __tile value in a loop, used again after it was the accumulator
NI static void loop(int n, unsigned char *out) {
  __tile1024i a = {16, 64}, b = {16, 64}, c = {16, 64};
  __tile_loadd(&a, x, 64);
  __tile_loadd(&b, y, 64);
  __tile_zero(&c);
  for (int i = 0; i < n; i++)
    __tile_dpbusd(&c, a, b);
  __tile_stored(out, 64, c);
}

int main(void) {
  amx_permission();
  for (int i = 0; i < 1024; i++) {
    x[i] = (unsigned char)(rnd() >> 11);
    y[i] = x[i];
    z[i] = x[i];
  }
  same_ab();
  separate_ab();
  printf("alias-both-sources %s\n", memcmp(r1, r2, 1024) ? "FAIL" : "ok");
  same_all();
  separate_all();
  printf("alias-all-three %s\n", memcmp(r1, r2, 1024) ? "FAIL" : "ok");
  loop(3, r1);
  loop(1, r2);
  int ok = 1;
  for (int i = 0; i < 256; i++)
    ok &= ((unsigned *)r1)[i] == 3u * ((unsigned *)r2)[i];
  printf("accumulate-in-a-loop %s\n", ok ? "ok" : "FAIL");
  return 0;
}
