/* SPDX-License-Identifier: 0BSD */
/* The function of mix.S written in C, and both compared. */
#include <stdio.h>
#include <string.h>
unsigned mix(const unsigned char *, unsigned char *);
static unsigned word(const unsigned char *p) { return p[0] | p[1] << 8 | p[2] << 16 | (unsigned)p[3] << 24; }
static unsigned plain(const unsigned char *in, unsigned char *out) {
  unsigned char s[16], t[16], both[32];
  unsigned c, any = 0;
  for (int i = 0; i < 16; i += 2) {
    unsigned w = (in[i] | in[i + 1] << 8) >> 4;
    s[i] = w, s[i + 1] = w >> 8;
  }
  for (int i = 0; i < 16; i++) t[i] = s[i] & 128 ? 0 : in[s[i] & 15], any |= s[i];
  for (int i = 0; i < 16; i += 4)
    if ((int)word(s + i) > (int)word(t + i)) memcpy(t + i, s + i, 4);
  memcpy(both, s, 16), memcpy(both + 16, t, 16);
  memcpy(out, both + 5, 16);
  c = word(out + 8) ^ word(in);
  for (int i = 0; i < 32; i++) c = c >> 1 ^ (c & 1 ? 0x82f63b78 : 0);
  return c + (any != 0);
}
int main(void) {
  unsigned bad = 0, x = 1;
  for (int n = 0; n < 1000; n++) {
    unsigned char in[16], a[16], b[16];
    for (int i = 0; i < 16; i++) x = x * 1664525 + 1013904223, in[i] = n ? x >> 24 : 0;
    bad += mix(in, a) != plain(in, b) || memcmp(a, b, 16);
  }
  printf("bits=%zu %s\n", 8 * sizeof(void *), bad ? "WRONG" : "match");
  return bad != 0;
}
