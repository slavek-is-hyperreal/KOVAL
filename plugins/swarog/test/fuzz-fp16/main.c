// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Two programs. Linked with one build of a generated program (-DRUN):
//   <kernels> <iterations> <0|1: the other rounding modes, DAZ and FTZ too> <file>   writes every result
// and the comparison:   <file native> <file reference> <file tested>
// DIFF: the tested build differs from the native and from the reference one. NATREF: it differs from the native
// build only: a fault of all lowered builds shows like this. CSR: a control bit of MXCSR changed. Exit 1: any of them.
#ifdef RUN // no C library headers: they are missing for i386 on many machines
#define __MM_MALLOC_H
typedef unsigned short uint16_t; typedef unsigned long long uint64_t; typedef struct file FILE;
int atoi(const char *); void *memcpy(void *, const void *, __SIZE_TYPE__); void *memset(void *, int, __SIZE_TYPE__);
FILE *fopen(const char *, const char *); __SIZE_TYPE__ fwrite(const void *, __SIZE_TYPE__, __SIZE_TYPE__, FILE *); int fclose(FILE *);
#else
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#endif
struct rec { int k, i; unsigned csr, after; unsigned char o[8192]; int m[64]; };
#ifdef RUN
#include <xmmintrin.h>
typedef void (*kf)(const unsigned char *, unsigned char *, int *);
extern const kf cur_tab[];
static uint64_t s = 88172645463325252ull;
static uint64_t rnd(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
int main(int c, char **v) {
  int nk = atoi(v[1]), it = atoi(v[2]), modes = atoi(v[3]);
  static struct rec r;
  static _Alignas(64) unsigned char in[4096], out[8192];
  FILE *f = fopen(v[4], "wb");
  if (!f) return 2;
  for (int k = 0; k < nk; k++)
    for (int i = 0; i < it; i++) {
      int cls = rnd() % 4;
      for (int j = 0; j < 4096; j += 2) {
        uint16_t u = rnd();
        switch (cls ? rnd() % 7 : 0) {
        case 1: u = 0x7c00 | (u & 0x83ff); break;
        case 2: u = 0x3c00 | (u & 0x80ff); break;
        case 3: u = u & 1 ? 0x3c00 : u & 0x8000; break;
        case 4: u &= 0x83ff; break;
        case 5: u = (u & 0x8fff) | 0x3000; break;
        }
        memcpy(in + j, &u, 2);
      }
      r.k = k; r.i = i; r.csr = 0x1f80;
      if (modes) r.csr |= (i & 3) << 13 | (i & 4 ? 0x40 : 0) | (i & 8 ? 0x8000 : 0);
      for (int j = 0; j < 64; j++) r.m[j] = (int)rnd();
      memset(out, 0, sizeof out);
      _mm_setcsr(r.csr);
      cur_tab[k](in, out, r.m);
      r.after = _mm_getcsr() & ~63u;
      _mm_setcsr(0x1f80);
      memcpy(r.o, out, sizeof out);
      if (fwrite(&r, sizeof r, 1, f) != 1) return 2;
    }
  return fclose(f) ? 2 : 0;
}
#else
int main(int c, char **v) {
  static struct rec r[3];
  FILE *f[3];
  int bad = 0, last = -1, n = 0;
  for (int q = 0; q < 3; q++) if (!(f[q] = fopen(v[q + 1], "rb"))) return 2;
  while (fread(&r[0], sizeof r[0], 1, f[0]) == 1) {
    n++;
    if (fread(&r[1], sizeof r[0], 1, f[1]) != 1 || fread(&r[2], sizeof r[0], 1, f[2]) != 1) return 2;
    if (r[2].after != r[2].csr) printf(" CSR k%d %x %x\n", r[2].k, r[2].csr, r[2].after), bad = 1;
    size_t len = sizeof r[0].o + sizeof r[0].m;
    if (!memcmp(r[2].o, r[0].o, len) || r[0].k == last) continue;
    last = r[0].k; bad = 1;
    int j = 0;
    while (j < 8190 && r[0].o[j] == r[2].o[j]) j++;
    j &= ~1;
    printf(" %s k%d iter %d csr %x slot %d byte %d nat %02x%02x ref %02x%02x low %02x%02x\n", memcmp(r[2].o, r[1].o, len) ? "DIFF" : "NATREF", r[0].k,
           r[0].i, r[0].csr, j / 64, j % 64, r[0].o[j + 1], r[0].o[j], r[1].o[j + 1], r[1].o[j], r[2].o[j + 1], r[2].o[j]);
  }
  return n ? bad : 2;
}
#endif
