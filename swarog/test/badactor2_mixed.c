// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.9: __bf16 and _Float16 values in one function. After bfloat became half the vectorizer of LLVM 23
// puts both kinds into one <4 x half> and multiplies the bf16 lanes by 1.0, an identity for a half that is no
// signalling NaN. bf16 numbers from 0x7c01 to 0x7dff (2^121 to almost 2^125) are signalling NaNs as halves and
// change. LLVM 18 and 19: the NaN test of four such lanes goes through float on a
// target without F16C (see 2.1).
// Exit 0: the bf16 values arrive unchanged.
#include <stdio.h>
#include <string.h>
typedef unsigned short u16;
typedef __bf16 V __attribute__((vector_size(16)));
#define NI __attribute__((noinline))
struct S { __bf16 v; V w; float f; };
NI static struct S wrap(__bf16 a, V b) { struct S r = {a, b, 1.f}; return r; }
static u16 bits(__bf16 b) { u16 u; memcpy(&u, &b, 2); return (u & 0x7fff) > 0x7f80 ? 0x7fc0 : u; }
static u16 hbits(_Float16 b) { u16 u; memcpy(&u, &b, 2); return (u & 0x7fff) > 0x7c00 ? 0x7e00 : u; }
static void put(unsigned char *o, u16 u) { memcpy(o, &u, 2); }
NI void far(const unsigned char *in, unsigned char *o) { // results stored far apart
  __bf16 a;
  _Float16 h, c = 3e-6;
  V z = {0};
  memcpy(&a, in, 2); memcpy(&h, in + 64, 2);
  __bf16 x = wrap(a, z).v;
  _Float16 m = c * h;
  __bf16 y = wrap(a, z).v;
  put(o, bits(x)); put(o + 128, bits(y)); put(o + 512, hbits(h)); put(o + 640, hbits(m));
}
NI void near(u16 *o, __bf16 a, __bf16 b, _Float16 h) { // results stored side by side
  _Float16 m = h * (_Float16)3e-6;
  o[0] = bits(a); o[1] = bits(b); o[2] = hbits(h); o[3] = hbits(m);
}

int main(void) {
  int bad[2] = {0};
  static unsigned char in[128], out[1024];
  _Float16 two = 2;
  memcpy(in + 64, &two, 2);
  for (unsigned i = 0; i < 65536; i++) {
    u16 v = (u16)i, g[2], n[4];
    if ((v & 0x7fff) > 0x7f80) continue;
    __bf16 b;
    memcpy(&b, &v, 2); memcpy(in, &v, 2);
    far(in, out);
    memcpy(&g[0], out, 2); memcpy(&g[1], out + 128, 2);
    if ((g[0] != v || g[1] != v) && !bad[0]++) printf("far %04x: got %04x and %04x\n", v, g[0], g[1]);
    near(n, b, b, two);
    if ((n[0] != v || n[1] != v) && !bad[1]++) printf("near %04x: got %04x and %04x\n", v, n[0], n[1]);
  }
  printf("wrong results: %d far, %d near\n", bad[0], bad[1]);
  return bad[0] || bad[1];
}
