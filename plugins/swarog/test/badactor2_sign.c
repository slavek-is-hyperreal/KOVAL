// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.1: sign operations a program does on the bits of a __bf16. After SWARog has turned bfloat into
// half, InstCombine writes them as fabs, fneg and fabs+fneg of half, which LLVM 18 and 19 compute through
// float (__extendhfsf2, __truncsfhf2 or vcvtph2ps, vcvtps2ph). bf16 numbers from 0x7c01 to 0x7dff (finite,
// 2^121 to almost 2^125) are signalling NaNs when read as half and come back with bit 9 set. Exit 0: every value
// except the bf16 signalling NaNs keeps its bits.
#ifdef SWAROG_NOLIBC
int printf(const char *, ...);
void *memcpy(void *, const void *, __SIZE_TYPE__);
#else
#include <stdio.h>
#include <string.h>
#endif
typedef unsigned short u16;
#define NI __attribute__((noinline))
static u16 bits(__bf16 b) { u16 r; memcpy(&r, &b, 2); return r; }
static __bf16 val(u16 b) { __bf16 r; memcpy(&r, &b, 2); return r; }
NI static __bf16 magnitude(__bf16 x) { return val(bits(x) & 0x7fff); }
NI static __bf16 minus(__bf16 x) { return val(bits(x) ^ 0x8000); }
NI static __bf16 below(__bf16 x) { return val(bits(x) | 0x8000); }
NI static __bf16 flip_if(__bf16 x, int c) { return c ? val(bits(x) ^ 0x8000) : x; }
NI static __bf16 sign_of(__bf16 x, __bf16 y) { return val((bits(x) & 0x7fff) | (bits(y) & 0x8000)); }

// The usual NaN test, (bits & 0x7fff) > 0x7f80, written twice so that its and becomes a fabs of half too.
static u16 clean(u16 u) {
  if (!(u & 0x7f80)) u &= 0x8000;
  if ((u & 0x7fff) > 0x7f80) u = 0x7fc0;
  return u;
}
NI static __bf16 larger(__bf16 a, __bf16 b) { return a > b ? a : b; }
NI void nan_test(const u16 *in, const int *c, u16 *out) {
  __bf16 x = val(clean(*in)), y = (*c & 1) ? x : val(0xff80), z = larger(val(0xff80), y);
  u16 u = bits(y), w = bits(z);
  out[0] = (u & 0x7fff) > 0x7f80 ? 0x7fc0 : u;
  out[64] = (w & 0x7fff) > 0x7f80 ? 0x7fc0 : w;
}

int main(void) {
  static const char *const name[6] = {"and 0x7fff", "xor 0x8000", "or 0x8000", "conditional xor", "copy sign", "NaN test"};
  int bad[6] = {0}, all = 0;
  for (unsigned i = 0; i < 65536; i++) {
    u16 h = (u16)i;
    if ((h & 0x7fff) > 0x7f80 && !(h & 0x40)) continue; // a signalling bf16 NaN: natively quieted too
    __bf16 x = val(h);
    u16 n[65] = {0};
    int one = 1;
    nan_test(&h, &one, n);
    u16 got[6] = {bits(magnitude(x)), bits(minus(x)), bits(below(x)), bits(flip_if(x, 1)), bits(sign_of(x, val(0x8000))),
                  n[0]};
    u16 want[6] = {h & 0x7fff, h ^ 0x8000, h | 0x8000, h ^ 0x8000, h | 0x8000,
                   h & 0x7f80 ? ((h & 0x7fff) > 0x7f80 ? 0x7fc0 : h) : h & 0x8000};
    for (int k = 0; k < 6; k++)
      if (got[k] != want[k] && !bad[k]++) printf("%s of %04x: got %04x, expected %04x\n", name[k], h, got[k], want[k]);
  }
  for (int k = 0; k < 6; k++) all += bad[k];
  printf("wrong results: %d\n", all);
  return all != 0;
}
