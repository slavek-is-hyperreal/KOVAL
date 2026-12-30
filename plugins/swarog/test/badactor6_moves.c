// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 6.2: operations that only move or flip bits of a half keep every bit, also of a signalling NaN and its
// payload. LLVM 16 to 20 computes some of them through float when AVX512-FP16 is missing. Exit 0: all right.
#ifdef SWAROG_NOLIBC
#define __MM_MALLOC_H
#endif
#include <immintrin.h>
int printf(const char *, ...);
#define NI __attribute__((noinline))
typedef unsigned short u16;
typedef union { u16 u; _Float16 f; } H;
typedef union { u16 u[32]; __m512h v; _Float16 f[32]; } V;
NI _Float16 neg(_Float16 x) { return -x; }
NI _Float16 fab(_Float16 x) { return __builtin_fabsf16(x); }
NI _Float16 bneg(_Float16 x) { H h = {.f = x}; h.u ^= 0x8000; return h.f; } // InstCombine makes an fneg of it
NI _Float16 babs(_Float16 x) { H h = {.f = x}; h.u &= 0x7fff; return h.f; }
NI _Float16 nabs(_Float16 x) { return -__builtin_fabsf16(x); }
NI _Float16 cps(_Float16 x, _Float16 y) { return __builtin_copysignf16(x, y); }
NI _Float16 sel(int c, _Float16 x, _Float16 y) { return c ? x : y; }
NI _Float16 selc(_Float16 a, _Float16 x, _Float16 y) { return a < 1.0f16 ? x : y; }
NI void mov(_Float16 *d, const _Float16 *s) { *d = *s; }
NI _Float16 id(_Float16 x) { return x; }
NI _Float16 ph(int n, const _Float16 *p, _Float16 x) { for (int i = 0; i < n; i++) if (p[i] != 0) x = p[i]; return x; }
NI void vol(volatile _Float16 *d, volatile _Float16 *s) { _Float16 t = *s; *d = t; }
NI void at(_Atomic _Float16 *d, _Atomic _Float16 *s) { *d = *s; }
NI _Float16 xch(_Atomic _Float16 *d, _Float16 x) { return __c11_atomic_exchange(d, x, 5); }
NI void vneg(V *d, const V *s) { d->v = -s->v; }
NI void vabs(V *d, const V *s) { d->v = __builtin_elementwise_abs(s->v); }
NI void vabsi(V *d, const V *s) { d->v = _mm512_abs_ph(s->v); }
NI void vcps(V *d, const V *s, const V *t) { d->v = __builtin_elementwise_copysign(s->v, t->v); }
NI void vsel(V *d, const V *s, const V *t, unsigned m) { d->v = _mm512_mask_blend_ph(m, s->v, t->v); }
NI void vlneg(_Float16 *d, const _Float16 *s, int n) { for (int i = 0; i < n; i++) d[i] = -s[i]; }
NI void vlabs(_Float16 *d, const _Float16 *s, int n) { for (int i = 0; i < n; i++) d[i] = __builtin_fabsf16(s[i]); }
NI _Float16 ext(__m512h v) { return ((V){.v = v}).f[17]; }
NI __m512h ins(__m512h v, _Float16 x) { v[19] = x; return v; }
NI __m128h setl(_Float16 x) { return _mm_set_sh(x); }
NI __m512h set1(_Float16 x) { return _mm512_set1_ph(x); }
NI __m128h movs(__m128h a, __m128h b) { return _mm_move_sh(a, b); }
NI __m512h shu(__m512h a) { return __builtin_shufflevector(a, a, 31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0); }
struct S { _Float16 a, b; }; NI struct S st(_Float16 x, _Float16 y) { struct S s = {y, x}; return s; }
#define SHORT(n) typedef _Float16 S##n __attribute__((ext_vector_type(n)));                              \
  NI void neg##n(_Float16 *d, const _Float16 *s) { S##n v; __builtin_memcpy(&v, s, 2 * n); v = -v; __builtin_memcpy(d, &v, 2 * n); } \
  NI void abs##n(_Float16 *d, const _Float16 *s) { S##n v; __builtin_memcpy(&v, s, 2 * n); v = __builtin_elementwise_abs(v); __builtin_memcpy(d, &v, 2 * n); }
SHORT(2) SHORT(3) SHORT(4) SHORT(5) SHORT(6) SHORT(8) SHORT(12)
static int bad;
static void is(const char *n, u16 g, u16 w) { if (g != w) { if (bad++ < 40) printf("%s: %04x, expected %04x\n", n, g, w); } }
static u16 lane(__m512h v, int i) { V t = {.v = v}; return t.u[i]; }
int main(void) {
  static const u16 in[] = {0x7d01, 0xfd01, 0x7c01, 0xfdff, 0x7e55, 0xfe55, 0x0001, 0x8001, 0x3c00, 0x7c00, 0x8000, 0};
  for (int k = 0; k < 12; k++) { u16 a = in[k], b = in[(k + 5) % 12]; H x = {a}, y = {b}, r, z; V v, w, d;
#define R1(n, e, want) r.f = (e); is(n, r.u, want)
    R1("neg", neg(x.f), a ^ 0x8000); R1("fabs", fab(x.f), a & 0x7fff); R1("xor", bneg(x.f), a ^ 0x8000); R1("and", babs(x.f), a & 0x7fff); r.f = nabs(x.f);
#ifdef QUIETS // strict flags: clang writes two conversions, which quiet; so does the native build
    if ((a & 0x7fff) > 0x7c00) r.u &= ~0x200, a & 0x200 ? r.u |= 0x200 : 0;
#endif
    is("-fabs", r.u, a | 0x8000); R1("copysign", cps(x.f, y.f), (a & 0x7fff) | (b & 0x8000));
    R1("select", sel(k & 1, x.f, y.f), k & 1 ? a : b); R1("select fcmp", selc(0, x.f, y.f), a); mov(&r.f, &x.f); is("move", r.u, a);
    R1("return", id(x.f), a); _Float16 one[2] = {0, 0}; R1("phi", ph(2, one, x.f), a); vol(&r.f, &x.f); is("volatile", r.u, a);
    at((void *)&r.f, (void *)&x.f); is("atomic", r.u, a); z = y; R1("exchange", xch((void *)&z, x.f), b); is("exchanged", z.u, a);
    for (int i = 0; i < 32; i++) v.u[i] = in[(i + k) % 12], w.u[i] = in[(i + k + 5) % 12];
#define VV(n, want) for (int i = 0; i < 32; i++) is(n, d.u[i], want)
    vneg(&d, &v); VV("v neg", v.u[i] ^ 0x8000); vabs(&d, &v); VV("v abs", v.u[i] & 0x7fff); vabsi(&d, &v); VV("abs_ph", v.u[i] & 0x7fff);
    vcps(&d, &v, &w); VV("v copysign", (v.u[i] & 0x7fff) | (w.u[i] & 0x8000)); vsel(&d, &v, &w, 0xA5A5C3C3u); VV("blend", 0xA5A5C3C3u >> i & 1 ? w.u[i] : v.u[i]);
    vlneg(d.f, v.f, 32); VV("loop neg", v.u[i] ^ 0x8000); vlabs(d.f, v.f, 32); VV("loop abs", v.u[i] & 0x7fff);
    R1("extract", ext(v.v), v.u[17]); is("insert", lane(ins(v.v, x.f), 19), a); is("set1", lane(set1(x.f), 21), a); d.v = shu(v.v); VV("shuffle", v.u[31 - i]);
    { __m128h q = setl(x.f); is("set_sh", (u16)_mm_cvtsi128_si32(_mm_castph_si128(q)), a); q = movs(_mm_setzero_ph(), q); is("move_sh", (u16)_mm_cvtsi128_si32(_mm_castph_si128(q)), a); }
#define SV(n) neg##n(d.f, v.f); for (int i = 0; i < n; i++) is("short neg " #n, d.u[i], v.u[i] ^ 0x8000); \
              abs##n(d.f, v.f); for (int i = 0; i < n; i++) is("short abs " #n, d.u[i], v.u[i] & 0x7fff);
    SV(2) SV(3) SV(4) SV(5) SV(6) SV(8) SV(12)
    struct S s = st(x.f, y.f); r.f = s.b; is("struct", r.u, a); }
  printf("wrong: %d\n", bad); return bad != 0; }
