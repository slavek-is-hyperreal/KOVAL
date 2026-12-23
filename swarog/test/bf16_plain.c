// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Plain __bf16 code, no intrinsic and no bf16 feature: arithmetic, comparisons, casts, the
// sign operations and classification, scalar and vector. Where the target has no bf16
// hardware SWARog writes bfloat as half (lower/bf16.inc) and these operations as float
// code, as the backend does; the oracle is this program built without SWARog. NaN inputs are
// quiet: the native backend quiets a signalling one on the way, a sign operation too.
#include "bf16_common.h"

typedef __bf16 V8 __attribute__((vector_size(16)));
NI static __bf16 add(__bf16 a, __bf16 b) { return a + b; }
NI static __bf16 mul_add(__bf16 a, __bf16 b, __bf16 c) { return a * b - c; }
NI static __bf16 quot(__bf16 a, __bf16 b) { return a / b; }
NI static int less(__bf16 a, __bf16 b) { return (a < b) | (a == b) << 1 | (a > b) << 2; }
NI static int to_int(__bf16 a) { return a > -1e6f && a < 1e6f ? (int)a : 7; }
NI static __bf16 from_int(int i) { return (__bf16)i; }
NI static __bf16 from_long(unsigned long long i) { return (__bf16)i; }
NI static __bf16 from_double(double d) { return (__bf16)d; }
NI static __bf16 from_float(float f) { return (__bf16)f; }
NI static int classes(__bf16 a) {
  return __builtin_isnan(a) | __builtin_isinf(a) << 1 | __builtin_isnormal(a) << 2 | __builtin_signbit(a) << 3 |
         __builtin_fpclassify(0, 16, 32, 48, 64, a);
}
NI static __bf16 minus(__bf16 a) { return -a; }
NI static __bf16 magnitude(__bf16 a) { return __builtin_fabsf(a); }
NI static __bf16 compound(__bf16 a, int n) {
  for (int i = 0; i < n; i++) a += 1;
  return a > 0 ? a : -a;
}
NI static V8 vadd(V8 a, V8 b) { return a + b; }
NI static V8 vdiv(V8 a, V8 b) { return a / b; }
NI static V8 vneg(V8 a) { return -a; }
NI static void vless(V8 a, V8 b, short *o) { __typeof__(a < b) r = a < b; memcpy(o, &r, 16); }

static uint16_t quiet(uint16_t v) { return (v & 0x7fff) > 0x7f80 ? v | 0x40 : v; }
// a NaN result: which payload a sum of two NaNs has depends on the order the compiler picks
static uint16_t canon(__bf16 v) { uint16_t u; memcpy(&u, &v, 2); return (u & 0x7fff) > 0x7f80 ? 0x7fc0 : u; }
static V8 canonv(V8 v) { uint16_t u[8]; memcpy(u, &v, 16); for (int i = 0; i < 8; i++) { __bf16 b; memcpy(&b, &u[i], 2); u[i] = canon(b); } memcpy(&v, u, 16); return v; }

int main(void) {
  uint64_t ha = H0, hc = H0, hv = H0, hs = H0;
  for (int i = 0; i < 8 * ITERS; i++) {
    V512 x = gen16(), y = gen16(), f = gen32();
    for (int k = 0; k < 32; k++) x.w[k] = quiet(x.w[k]), y.w[k] = quiet(y.w[k]);
    __bf16 a, b, c;
    memcpy(&a, &x.w[0], 2); memcpy(&b, &y.w[0], 2); memcpy(&c, &x.w[1], 2);
    float fl;
    memcpy(&fl, &f.d[0], 4);
    V8 va, vb;
    memcpy(&va, x.b, 16); memcpy(&vb, y.b, 16);
    int n = (int)(rnd() & 3);
    unsigned long long u = rnd() >> (rnd() & 63);
    double d = (double)fl * (1.0 + (double)(int)rnd() * 0x1p-55);
    HASH(ha, canon(add(a, b))); HASH(ha, canon(mul_add(a, b, c))); HASH(ha, canon(quot(a, b)));
    HASH(ha, canon(compound(a, n)));
    HASH(hc, less(a, b)); HASH(hc, to_int(a)); HASH(hc, canon(from_int((int)u))); HASH(hc, canon(from_long(u)));
    HASH(hc, canon(from_double(d))); HASH(hc, canon(from_float(fl))); HASH(hc, classes(a));
    HASH(hs, canon(minus(a))); HASH(hs, canon(magnitude(a)));
    short o[8];
    vless(va, vb, o);
    HASH(hv, canonv(vadd(va, vb))); HASH(hv, canonv(vdiv(va, vb))); HASH(hv, canonv(vneg(va))); hv = hbytes(hv, o, 16);
  }
  put("bf16_arith", ha); put("bf16_conv", hc); put("bf16_sign", hs); put("bf16_vec_ops", hv);
  return 0;
}
