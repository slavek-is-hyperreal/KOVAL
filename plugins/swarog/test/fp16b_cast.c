// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5C fp16b: casts, arithmetic and compares written in plain C on _Float16 (scalars, loops, vectors), in seven
// MXCSR modes. Built twice: with the default flags (generic instructions) and with -frounding-math (constrained
// intrinsics). A half in the range of the integer only: what C leaves undefined is not asked for. Findings 4.1 to 4.4
// of the reviews.
#include "fp16b_common.h"
#pragma clang fp contract(off)
#define NI __attribute__((noinline)) static
typedef _Float16 V8 __attribute__((vector_size(16)));
typedef _Float16 V16 __attribute__((vector_size(32)));
typedef double D8 __attribute__((vector_size(64)));
typedef struct { uint64_t i[16]; double d[16]; float f[16]; _Float16 a[16], b[16]; } In;
typedef void (*fn)(const In *, H *);

// integers and floating point to half: one value, a loop, a vector
#define TOHALF(name, T, src)                                                                  \
  NI void s_##name(const In *x, H *o) { for (int k = 0; k < 16; k += 5) { T v = (T)x->src[k]; _Float16 r = (_Float16)v; memcpy(&o->h[k], &r, 2); } } \
  NI void l_##name(const In *x, H *o) { T t[16]; _Float16 r[16]; for (int k = 0; k < 16; k++) t[k] = (T)x->src[k]; \
    __asm__("" : : "r"(t) : "memory"); for (int k = 0; k < 16; k++) r[k] = (_Float16)t[k]; memcpy(o, r, sizeof r); } \
  NI void v_##name(const In *x, H *o) { typedef T W __attribute__((vector_size(8 * sizeof(T)))); W t; for (int k = 0; k < 8; k++) t[k] = (T)x->src[k]; \
    __asm__("" : : "r"(&t) : "memory"); V8 r = __builtin_convertvector(t, V8); memcpy(o, &r, sizeof r); }
TOHALF(i8, int8_t, i) TOHALF(u8, uint8_t, i) TOHALF(i16, int16_t, i) TOHALF(u16, uint16_t, i)
TOHALF(i32, int32_t, i) TOHALF(u32, uint32_t, i) TOHALF(i64, int64_t, i) TOHALF(u64, uint64_t, i)
// widths between 18 and 32 bits: a scalar and a loop (clang has no vectors of them)
typedef signed _BitInt(24) i24;
typedef unsigned _BitInt(24) u24;
#define ODDINT(T)                                                                             \
  NI void s_##T(const In *x, H *o) { for (int k = 0; k < 16; k += 5) { T v = (T)x->i[k]; _Float16 r = (_Float16)v; memcpy(&o->h[k], &r, 2); } } \
  NI void l_##T(const In *x, H *o) { T t[16]; _Float16 r[16]; for (int k = 0; k < 16; k++) t[k] = (T)x->i[k]; \
    __asm__("" : : "r"(t) : "memory"); for (int k = 0; k < 16; k++) r[k] = (_Float16)t[k]; memcpy(o, r, sizeof r); }
ODDINT(i24) ODDINT(u24)
TOHALF(f64, double, d) TOHALF(f32, float, f)

#define BIN(name, op)                                                                         \
  NI void s_##name(const In *x, H *o) { _Float16 r = x->a[0] op x->b[0]; memcpy(o, &r, 2); }  \
  NI void v_##name(const In *x, H *o) { V16 a, b; memcpy(&a, x->a, 32); memcpy(&b, x->b, 32); V16 r = a op b; memcpy(o, &r, 32); }
BIN(add, +) BIN(sub, -) BIN(mul, *) BIN(div, /)
#define CMP(name, op)                                                                         \
  NI void s_##name(const In *x, H *o) { for (int k = 0; k < 16; k++) o->h[k] = x->a[k] op x->b[k]; }
CMP(lt, <) CMP(le, <=) CMP(eq, ==) CMP(ne, !=) CMP(gt, >)
NI void s_sqrt(const In *x, H *o) { for (int k = 0; k < 4; k++) { _Float16 r = __builtin_sqrtf16(x->a[k]); memcpy(&o->h[k], &r, 2); } }
NI void s_fma(const In *x, H *o) { for (int k = 0; k < 4; k++) { _Float16 r = __builtin_fmaf16(x->a[k], x->b[k], x->a[k + 4]); memcpy(&o->h[k], &r, 2); } }
NI void s_wide(const In *x, H *o) { for (int k = 0; k < 8; k++) { double r = x->a[k]; memcpy(&o->q[k], &r, 8); } }
#define TOINT(name, T, lo, hi)                                                                \
  NI void s_##name(const In *x, H *o) { for (int k = 0; k < 8; k++) { float v = x->a[k]; o->q[k] = v > lo && v < hi ? (uint64_t)(T)x->a[k] : 7; } }
TOINT(ti16, int16_t, -32769.0f, 32768.0f) TOINT(tu16, uint16_t, -1.0f, 65536.0f) TOINT(ti32, int32_t, -65536.0f, 65536.0f)
TOINT(tu32, uint32_t, -1.0f, 65536.0f) TOINT(ti64, int64_t, -65536.0f, 65536.0f) TOINT(tu64, uint64_t, -1.0f, 65536.0f)

static const struct { const char *n; fn f; } ops[] = {
#define E3(n) {"s_" #n, s_##n}, {"l_" #n, l_##n}, {"v_" #n, v_##n},
#define E2(n) {"s_" #n, s_##n}, {"v_" #n, v_##n},
#define E1(n) {"s_" #n, s_##n},
    E3(i8) E3(u8) E3(i16) E3(u16) E3(i32) E3(u32) E3(i64) E3(u64) E3(f64) E3(f32) {"s_i24", s_i24}, {"l_i24", l_i24}, {"s_u24", s_u24}, {"l_u24", l_u24}, E2(add) E2(sub) E2(mul) E2(div)
    E1(lt) E1(le) E1(eq) E1(ne) E1(gt) E1(sqrt) E1(fma) E1(wide) E1(ti16) E1(tu16) E1(ti32) E1(tu32) E1(ti64) E1(tu64)};

static int isnan16(uint16_t h) { return (h & 0x7fff) > 0x7c00; }
static void fill(In *x, int it) {
  static const uint64_t edge[] = {0, 1, 2, 2047, 2048, 2049, 2051, 4097, 4099, 65503, 65504, 65505, 65519, 65520, 65521, 65535, 65536, 131071, 131072,
      131073, 0x7fffffff, 0x80000000, 0x80000001, 0xffffffff, 0x100000000ull, 0x7fffffffffffffffull, 0x8000000000000000ull, 0x8000000000000001ull};
  static const uint64_t dedge[] = {0, 0x8000000000000000ull, 1, 0x8000000000000001ull, 0x000fffffffffffffull, 0x3ff0040000000000ull, 0x3ff0040000000001ull,
      0x3ff003ffffffffffull, 0x3ff00c0000000000ull, 0x40effc0000000000ull, 0x40effbffffffffffull, 0x40effc0000000001ull, 0x3e60000000000000ull, 0x3e60000000000001ull,
      0x3e5fffffffffffffull, 0x3f0ff80000000000ull, 0x3f0ffc0000000000ull, 0x7ff0000000000000ull, 0xfff0000000000000ull, 0x7ff8000000000000ull, 0x7ff0040000000001ull, 0xfff4000000000000ull};
  static const uint32_t fedge[] = {0, 0x80000000u, 1, 0x80000001u, 0x007fffff, 0x3f801000, 0x3f801001, 0x3f800fff, 0x3f803000, 0x477fe000, 0x477ff000, 0x477fefff,
      0x33000000, 0x33000001, 0x32ffffff, 0x387fe000, 0x387ff000, 0x7f800000, 0xff800000u, 0x7fc00000, 0x7f802001, 0xffa00000u};
  for (int k = 0; k < 16; k++) {
    unsigned at = (unsigned)it * 16 + k;
    uint64_t r = rnd_double(), v = edge[at % COUNTOF(edge)], d = at < 4096 ? dedge[at % COUNTOF(dedge)] : r;
    x->i[k] = at % 3 == 0 ? v : at % 3 == 1 ? 0 - v : r >> (at % 61);
    memcpy(&x->d[k], &d, 8);
    uint32_t f = at < 4096 ? fedge[at % COUNTOF(fedge)] : (uint32_t)rnd_single();
    memcpy(&x->f[k], &f, 4);
    uint16_t a = at & 1 ? half_edge[(at / 2) % COUNTOF(half_edge)] : (uint16_t)r, b = at & 2 ? half_edge[(at * 7) % COUNTOF(half_edge)] : (uint16_t)(r >> 20);
    if (isnan16(a) || isnan16(b)) { // which of two NaNs comes out is not what this test asks
      if (isnan16(a)) b = (uint16_t)(b & 0x3fff); else a = (uint16_t)(a & 0x3fff);
    }
    memcpy(&x->a[k], &a, 2);
    memcpy(&x->b[k], &b, 2);
  }
  for (int k = 0; k < 4; k++) { // at most one NaN in a fused operation
    uint16_t a[2]; memcpy(a, &x->a[k], 2); memcpy(a + 1, &x->a[k + 4], 2);
    uint16_t b; memcpy(&b, &x->b[k], 2);
    if (isnan16(a[1]) && (isnan16(a[0]) || isnan16(b))) { a[1] &= 0x3fff; memcpy(&x->a[k + 4], a + 1, 2); }
    // 0 * infinity + NaN: the emulator is wrong there (float512_fmaspecial.c)
    if (isnan16(a[1]) && (((a[0] & 0x7fff) == 0x7c00) || ((b & 0x7fff) == 0x7c00))) { a[1] &= 0x3fff; memcpy(&x->a[k + 4], a + 1, 2); }
  }
}
int main(void) {
  static In x;
  for (unsigned n = 0; n < COUNTOF(ops); n++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      rng_state = 0x9E3779B97F4A7C15ull + n;
      for (int it = 0; it < 1200; it++) {
        H o;
        memset(&o, 0, sizeof o);
        fill(&x, it);
        __asm__("" : : "r"(&x) : "memory");
        _mm_setcsr(csr_of[m]);
        ops[n].f(&x, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, sizeof o);
      }
      printf("%s-%s %016llx\n", ops[n].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
