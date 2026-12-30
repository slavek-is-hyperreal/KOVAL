// SPDX-License-Identifier: 0BSD
// Compares the kernels with plain C. Prints "match" and exits with 0 when every value is right.
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>
void half_kernel(const unsigned short *, const unsigned short *, const unsigned short *, const unsigned short *, unsigned short *);
void tiles_int8(const signed char (*)[64], const signed char (*)[64], int (*)[16]);
void tiles_bf16(const unsigned short (*)[32], const unsigned short (*)[32], float (*)[16]);
static unsigned short small(int v) { // a whole number below 2048 as a half
  int e = 0, m = v < 0 ? -v : v;
  if (!m) return 0;
  while (m >> (e + 1)) e++;
  return (unsigned short)((v < 0) << 15 | (e + 15) << 10 | ((m << (10 - e)) & 1023));
}
static unsigned short brain(int v) { float f = (float)v; unsigned u; memcpy(&u, &f, 4); return (unsigned short)(u >> 16); }
int main(void) {
  int bad = 0;
  unsigned short a[32], b[32], c[32], d[32], r[32], want[32];
  for (int i = 0; i < 32; i++) {
    a[i] = small(i - 9), b[i] = small(2 * i), c[i] = small(40 - i), d[i] = small(1);
    want[i] = small((i - 9) * 2 * i + 40 - i);
  }
  a[1] = 0x3c20, b[1] = 0x3c10, c[1] = 1, want[1] = 0x3c31; // two roundings would give 0x3c30
  a[2] = 0, c[2] = 0, d[2] = 0;                             // 0 / 0: any NaN
  half_kernel(a, b, c, d, r);
  for (int i = 0; i < 32; i++)
    if (i == 2 ? (r[i] & 0x7fff) <= 0x7c00 : r[i] != want[i]) printf("half %d: %04x, not %04x\n", i, r[i], want[i]), bad++;
  static signed char x[16][64], y[16][64];
  static unsigned short p[16][32], q[16][32];
  static int s[16][16], t[16][16];
  static float f[16][16], g[16][16];
  syscall(SYS_arch_prctl, 0x1023, 18); // permission to use tiles, where the processor has them
  for (int i = 0; i < 16; i++) {
    for (int j = 0; j < 64; j++) x[i][j] = (signed char)(i * 37 + j * 11), y[i][j] = (signed char)(i * 5 - j * 29);
    for (int j = 0; j < 32; j++) p[i][j] = brain((i * 3 + j) % 11 - 5), q[i][j] = brain((i + j * 7) % 13 - 6);
  }
  for (int i = 0; i < 16; i++)
    for (int j = 0; j < 16; j++) {
      s[i][j] = t[i][j] = i - j;
      f[i][j] = (float)(i + j);
      int w = i + j;
      for (int k = 0; k < 64; k++) t[i][j] += x[i][k] * y[k / 4][4 * j + k % 4];
      for (int k = 0; k < 32; k++) w += ((i * 3 + k) % 11 - 5) * ((k / 2 + (2 * j + k % 2) * 7) % 13 - 6);
      g[i][j] = (float)w;
    }
  tiles_int8(x, y, s);
  tiles_bf16(p, q, f);
  if (memcmp(s, t, sizeof s)) puts("AMX INT8 differs"), bad++;
  if (memcmp(f, g, sizeof f)) puts("AMX BF16 differs"), bad++;
  puts(bad ? "MISMATCH" : "match");
  return bad != 0;
}
