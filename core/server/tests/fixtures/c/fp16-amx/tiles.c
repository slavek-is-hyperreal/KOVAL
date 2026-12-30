// SPDX-License-Identifier: 0BSD
#include <immintrin.h>
#include <string.h>
static void configure(void) {
  struct { unsigned char palette, start, rsvd[14]; unsigned short colsb[16]; unsigned char rows[16]; } c;
  memset(&c, 0, sizeof c);
  c.palette = 1;
  for (int i = 0; i < 3; i++) c.colsb[i] = 64, c.rows[i] = 16;
  _tile_loadconfig(&c);
}
void tiles_int8(const signed char a[16][64], const signed char b[16][64], int r[16][16]) {
  configure();
  _tile_loadd(0, r, 64);
  _tile_loadd(1, a, 64);
  _tile_loadd(2, b, 64);
  _tile_dpbssd(0, 1, 2);
  _tile_stored(0, r, 64);
  _tile_release();
}
void tiles_bf16(const unsigned short a[16][32], const unsigned short b[16][32], float r[16][16]) {
  configure();
  _tile_loadd(0, r, 64);
  _tile_loadd(1, a, 64);
  _tile_loadd(2, b, 64);
  _tile_dpbf16ps(0, 1, 2);
  _tile_stored(0, r, 64);
  _tile_release();
}
