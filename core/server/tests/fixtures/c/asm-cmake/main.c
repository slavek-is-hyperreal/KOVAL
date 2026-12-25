/* SPDX-License-Identifier: 0BSD */
/* The same function in C and from assembly files that took different ways to the assembler. */
#include <stdio.h>
#ifndef FUNCTIONS
#define FUNCTIONS F(by_cc) F(by_gcc) F(by_as)
#endif
#define F(n) unsigned n(unsigned, unsigned);
FUNCTIONS
#undef F
static unsigned plain(unsigned x, unsigned y) {
  unsigned p = 0, k = 0, z = 0, r;
  for (int i = 0; i < 32; i++)
    if (y >> i & 1) p |= (x >> i & 1) << k++;
  while (z < 32 && !(y >> (31 - z) & 1)) z++;
  r = ((x << (y & 31)) ^ p) + z;
  return r >> 24 | (r >> 8 & 0xff00) | (r << 8 & 0xff0000) | r << 24;
}
int main(void) {
  unsigned bad = 0, x = 0x12345678, y = 0;
  for (int i = 0; i < 1000; i++) {
#define F(n) bad += n(x, y) != plain(x, y);
    FUNCTIONS
#undef F
    x = x * 1664525 + 1013904223;
    y = x ^ x >> 13;
  }
  printf("bits=%zu %s\n", 8 * sizeof(void *), bad ? "WRONG" : "match");
  return bad != 0;
}
