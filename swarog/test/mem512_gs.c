// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Stage 5B mem512: AVX-512 gather and scatter of 128, 256 and 512 bits, both name styles (the
// mask.* names that clang writes, and the names with an integer mask that Rust calls), every scale.
// The table lies between two PROT_NONE areas; every masked-off element gets an index into one of
// them (or, for 64-bit indices, anywhere), so reading or writing it kills the program. Scatters
// hash the whole table afterwards, so a wrong order of overlapping stores shows. The "far" runs
// give a base pointer 2^29 * scale bytes away from the table: the index must be sign extended
// before it is scaled.
#include "equiv_common.h"

typedef __SIZE_TYPE__ sz;
void *mmap(void *, sz, int, int, int, long);
int mprotect(void *, sz, int);
void abort(void);

#define AREA 0x10000
static unsigned char *tab; // the middle of the accessible area

typedef union {
  int32_t d[16];
  long long q[8];
  uint8_t b[64];
  __m128 xs; __m256 ys; __m512 zs;
  __m128d xd; __m256d yd; __m512d zd;
  __m128i xi; __m256i yi; __m512i zi;
} V;

typedef int v4si __attribute__((vector_size(16)));
typedef int v8si __attribute__((vector_size(32)));
typedef int v16si __attribute__((vector_size(64)));
typedef long long v2di __attribute__((vector_size(16)));
typedef long long v4di __attribute__((vector_size(32)));
typedef long long v8di __attribute__((vector_size(64)));
typedef float v4sf __attribute__((vector_size(16)));
typedef float v8sf __attribute__((vector_size(32)));
typedef float v16sf __attribute__((vector_size(64)));
typedef double v2df __attribute__((vector_size(16)));
typedef double v4df __attribute__((vector_size(32)));
typedef double v8df __attribute__((vector_size(64)));

typedef void (*gfn)(const V *src, const unsigned char *base, const V *idx, unsigned m, V *o);
typedef void (*sfn)(unsigned char *base, unsigned m, const V *idx, const V *data);
#define IN(type, p) (*(const volatile type *)(p))

// gather: the C intrinsic (mask.*) and the integer-mask name, per scale
#define GS(name, scale, rt, call)                                                                        \
  __attribute__((noinline)) static void name##_##scale(const V *s, const unsigned char *base,           \
                                                       const V *idx, unsigned m, V *o) {                \
    rt r = call;                                                                                         \
    memcpy(o, &r, sizeof r);                                                                             \
  }
#define G4(name, rt, call) GS(name, 1, rt, call(1)) GS(name, 2, rt, call(2)) GS(name, 4, rt, call(4)) GS(name, 8, rt, call(8))
#define RAWG(name, llvm, rt, it, mt)                                                                     \
  rt raw_##name(rt, const void *, it, mt, int) __asm__("llvm.x86.avx512." llvm);                        \
  GS(raw##name, 1, rt, raw_##name(IN(rt, s), base, IN(it, idx), (mt)m, 1))                              \
  GS(raw##name, 2, rt, raw_##name(IN(rt, s), base, IN(it, idx), (mt)m, 2))                              \
  GS(raw##name, 4, rt, raw_##name(IN(rt, s), base, IN(it, idx), (mt)m, 4))                              \
  GS(raw##name, 8, rt, raw_##name(IN(rt, s), base, IN(it, idx), (mt)m, 8))

#define A_dpd(S) _mm512_mask_i32gather_pd(IN(__m512d, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_dps(S) _mm512_mask_i32gather_ps(IN(__m512, s), (__mmask16)m, IN(__m512i, idx), (const void *)base, S)
#define A_dpq(S) _mm512_mask_i32gather_epi64(IN(__m512i, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_dpi(S) _mm512_mask_i32gather_epi32(IN(__m512i, s), (__mmask16)m, IN(__m512i, idx), (const void *)base, S)
#define A_qpd(S) _mm512_mask_i64gather_pd(IN(__m512d, s), (__mmask8)m, IN(__m512i, idx), (const void *)base, S)
#define A_qps(S) _mm512_mask_i64gather_ps(IN(__m256, s), (__mmask8)m, IN(__m512i, idx), (const void *)base, S)
#define A_qpq(S) _mm512_mask_i64gather_epi64(IN(__m512i, s), (__mmask8)m, IN(__m512i, idx), (const void *)base, S)
#define A_qpi(S) _mm512_mask_i64gather_epi32(IN(__m256i, s), (__mmask8)m, IN(__m512i, idx), (const void *)base, S)
#define A_siv2df(S) _mm_mmask_i32gather_pd(IN(__m128d, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv2di(S) _mm_mmask_i32gather_epi64(IN(__m128i, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv4df(S) _mm256_mmask_i32gather_pd(IN(__m256d, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv4di(S) _mm256_mmask_i32gather_epi64(IN(__m256i, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv4sf(S) _mm_mmask_i32gather_ps(IN(__m128, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv4si(S) _mm_mmask_i32gather_epi32(IN(__m128i, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_siv8sf(S) _mm256_mmask_i32gather_ps(IN(__m256, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_siv8si(S) _mm256_mmask_i32gather_epi32(IN(__m256i, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_div2df(S) _mm_mmask_i64gather_pd(IN(__m128d, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_div2di(S) _mm_mmask_i64gather_epi64(IN(__m128i, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_div4df(S) _mm256_mmask_i64gather_pd(IN(__m256d, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_div4di(S) _mm256_mmask_i64gather_epi64(IN(__m256i, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_div4sf(S) _mm_mmask_i64gather_ps(IN(__m128, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_div4si(S) _mm_mmask_i64gather_epi32(IN(__m128i, s), (__mmask8)m, IN(__m128i, idx), (const void *)base, S)
#define A_div8sf(S) _mm256_mmask_i64gather_ps(IN(__m128, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)
#define A_div8si(S) _mm256_mmask_i64gather_epi32(IN(__m128i, s), (__mmask8)m, IN(__m256i, idx), (const void *)base, S)

G4(dpd, __m512d, A_dpd) G4(dps, __m512, A_dps) G4(dpq, __m512i, A_dpq) G4(dpi, __m512i, A_dpi)
G4(qpd, __m512d, A_qpd) G4(qps, __m256, A_qps) G4(qpq, __m512i, A_qpq) G4(qpi, __m256i, A_qpi)
G4(siv2df, __m128d, A_siv2df) G4(siv2di, __m128i, A_siv2di) G4(siv4df, __m256d, A_siv4df) G4(siv4di, __m256i, A_siv4di)
G4(siv4sf, __m128, A_siv4sf) G4(siv4si, __m128i, A_siv4si) G4(siv8sf, __m256, A_siv8sf) G4(siv8si, __m256i, A_siv8si)
G4(div2df, __m128d, A_div2df) G4(div2di, __m128i, A_div2di) G4(div4df, __m256d, A_div4df) G4(div4di, __m256i, A_div4di)
G4(div4sf, __m128, A_div4sf) G4(div4si, __m128i, A_div4si) G4(div8sf, __m128, A_div8sf) G4(div8si, __m128i, A_div8si)

RAWG(dpd, "gather.dpd.512", v8df, v8si, unsigned char)
RAWG(dps, "gather.dps.512", v16sf, v16si, unsigned short)
RAWG(dpq, "gather.dpq.512", v8di, v8si, unsigned char)
RAWG(dpi, "gather.dpi.512", v16si, v16si, unsigned short)
RAWG(qpd, "gather.qpd.512", v8df, v8di, unsigned char)
RAWG(qps, "gather.qps.512", v8sf, v8di, unsigned char)
RAWG(qpq, "gather.qpq.512", v8di, v8di, unsigned char)
RAWG(qpi, "gather.qpi.512", v8si, v8di, unsigned char)
RAWG(siv2df, "gather3siv2.df", v2df, v4si, unsigned char)
RAWG(siv2di, "gather3siv2.di", v2di, v4si, unsigned char)
RAWG(siv4df, "gather3siv4.df", v4df, v4si, unsigned char)
RAWG(siv4di, "gather3siv4.di", v4di, v4si, unsigned char)
RAWG(siv4sf, "gather3siv4.sf", v4sf, v4si, unsigned char)
RAWG(siv4si, "gather3siv4.si", v4si, v4si, unsigned char)
RAWG(siv8sf, "gather3siv8.sf", v8sf, v8si, unsigned char)
RAWG(siv8si, "gather3siv8.si", v8si, v8si, unsigned char)
RAWG(div2df, "gather3div2.df", v2df, v2di, unsigned char)
RAWG(div2di, "gather3div2.di", v2di, v2di, unsigned char)
RAWG(div4df, "gather3div4.df", v4df, v4di, unsigned char)
RAWG(div4di, "gather3div4.di", v4di, v4di, unsigned char)
RAWG(div4sf, "gather3div4.sf", v4sf, v2di, unsigned char)
RAWG(div4si, "gather3div4.si", v4si, v2di, unsigned char)
RAWG(div8sf, "gather3div8.sf", v4sf, v4di, unsigned char)
RAWG(div8si, "gather3div8.si", v4si, v4di, unsigned char)

// scatter
#define SS(name, scale, call)                                                                        \
  __attribute__((noinline)) static void name##_##scale(unsigned char *base, unsigned m, const V *idx, \
                                                       const V *data) {                              \
    call;                                                                                            \
  }
#define S4(name, call) SS(name, 1, call(1)) SS(name, 2, call(2)) SS(name, 4, call(4)) SS(name, 8, call(8))
#define RAWS(name, llvm, dt, it, mt)                                                                 \
  void raw_s##name(void *, mt, it, dt, int) __asm__("llvm.x86.avx512." llvm);                       \
  SS(raws##name, 1, raw_s##name(base, (mt)m, IN(it, idx), IN(dt, data), 1))                          \
  SS(raws##name, 2, raw_s##name(base, (mt)m, IN(it, idx), IN(dt, data), 2))                          \
  SS(raws##name, 4, raw_s##name(base, (mt)m, IN(it, idx), IN(dt, data), 4))                          \
  SS(raws##name, 8, raw_s##name(base, (mt)m, IN(it, idx), IN(dt, data), 8))

#define B_dpd(S) _mm512_mask_i32scatter_pd((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m512d, data), S)
#define B_dps(S) _mm512_mask_i32scatter_ps((void *)base, (__mmask16)m, IN(__m512i, idx), IN(__m512, data), S)
#define B_dpq(S) _mm512_mask_i32scatter_epi64((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m512i, data), S)
#define B_dpi(S) _mm512_mask_i32scatter_epi32((void *)base, (__mmask16)m, IN(__m512i, idx), IN(__m512i, data), S)
#define B_qpd(S) _mm512_mask_i64scatter_pd((void *)base, (__mmask8)m, IN(__m512i, idx), IN(__m512d, data), S)
#define B_qps(S) _mm512_mask_i64scatter_ps((void *)base, (__mmask8)m, IN(__m512i, idx), IN(__m256, data), S)
#define B_qpq(S) _mm512_mask_i64scatter_epi64((void *)base, (__mmask8)m, IN(__m512i, idx), IN(__m512i, data), S)
#define B_qpi(S) _mm512_mask_i64scatter_epi32((void *)base, (__mmask8)m, IN(__m512i, idx), IN(__m256i, data), S)
#define B_siv2df(S) _mm_mask_i32scatter_pd((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128d, data), S)
#define B_siv2di(S) _mm_mask_i32scatter_epi64((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128i, data), S)
#define B_siv4df(S) _mm256_mask_i32scatter_pd((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m256d, data), S)
#define B_siv4di(S) _mm256_mask_i32scatter_epi64((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m256i, data), S)
#define B_siv4sf(S) _mm_mask_i32scatter_ps((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128, data), S)
#define B_siv4si(S) _mm_mask_i32scatter_epi32((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128i, data), S)
#define B_siv8sf(S) _mm256_mask_i32scatter_ps((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m256, data), S)
#define B_siv8si(S) _mm256_mask_i32scatter_epi32((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m256i, data), S)
#define B_div2df(S) _mm_mask_i64scatter_pd((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128d, data), S)
#define B_div2di(S) _mm_mask_i64scatter_epi64((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128i, data), S)
#define B_div4df(S) _mm256_mask_i64scatter_pd((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m256d, data), S)
#define B_div4di(S) _mm256_mask_i64scatter_epi64((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m256i, data), S)
#define B_div4sf(S) _mm_mask_i64scatter_ps((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128, data), S)
#define B_div4si(S) _mm_mask_i64scatter_epi32((void *)base, (__mmask8)m, IN(__m128i, idx), IN(__m128i, data), S)
#define B_div8sf(S) _mm256_mask_i64scatter_ps((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m128, data), S)
#define B_div8si(S) _mm256_mask_i64scatter_epi32((void *)base, (__mmask8)m, IN(__m256i, idx), IN(__m128i, data), S)

S4(sdpd, B_dpd) S4(sdps, B_dps) S4(sdpq, B_dpq) S4(sdpi, B_dpi) S4(sqpd, B_qpd) S4(sqps, B_qps) S4(sqpq, B_qpq) S4(sqpi, B_qpi)
S4(ssiv2df, B_siv2df) S4(ssiv2di, B_siv2di) S4(ssiv4df, B_siv4df) S4(ssiv4di, B_siv4di)
S4(ssiv4sf, B_siv4sf) S4(ssiv4si, B_siv4si) S4(ssiv8sf, B_siv8sf) S4(ssiv8si, B_siv8si)
S4(sdiv2df, B_div2df) S4(sdiv2di, B_div2di) S4(sdiv4df, B_div4df) S4(sdiv4di, B_div4di)
S4(sdiv4sf, B_div4sf) S4(sdiv4si, B_div4si) S4(sdiv8sf, B_div8sf) S4(sdiv8si, B_div8si)

RAWS(dpd, "scatter.dpd.512", v8df, v8si, unsigned char)
RAWS(dps, "scatter.dps.512", v16sf, v16si, unsigned short)
RAWS(dpq, "scatter.dpq.512", v8di, v8si, unsigned char)
RAWS(dpi, "scatter.dpi.512", v16si, v16si, unsigned short)
RAWS(qpd, "scatter.qpd.512", v8df, v8di, unsigned char)
RAWS(qps, "scatter.qps.512", v8sf, v8di, unsigned char)
RAWS(qpq, "scatter.qpq.512", v8di, v8di, unsigned char)
RAWS(qpi, "scatter.qpi.512", v8si, v8di, unsigned char)
RAWS(siv2df, "scattersiv2.df", v2df, v4si, unsigned char)
RAWS(siv2di, "scattersiv2.di", v2di, v4si, unsigned char)
RAWS(siv4df, "scattersiv4.df", v4df, v4si, unsigned char)
RAWS(siv4di, "scattersiv4.di", v4di, v4si, unsigned char)
RAWS(siv4sf, "scattersiv4.sf", v4sf, v4si, unsigned char)
RAWS(siv4si, "scattersiv4.si", v4si, v4si, unsigned char)
RAWS(siv8sf, "scattersiv8.sf", v8sf, v8si, unsigned char)
RAWS(siv8si, "scattersiv8.si", v8si, v8si, unsigned char)
RAWS(div2df, "scatterdiv2.df", v2df, v2di, unsigned char)
RAWS(div2di, "scatterdiv2.di", v2di, v2di, unsigned char)
RAWS(div4df, "scatterdiv4.df", v4df, v4di, unsigned char)
RAWS(div4di, "scatterdiv4.di", v4di, v4di, unsigned char)
RAWS(div4sf, "scatterdiv4.sf", v4sf, v2di, unsigned char)
RAWS(div4si, "scatterdiv4.si", v4si, v2di, unsigned char)
RAWS(div8sf, "scatterdiv8.sf", v4sf, v4di, unsigned char)
RAWS(div8si, "scatterdiv8.si", v4si, v4di, unsigned char)

// name, index bits, number of indices
#define F4(f) {f##_1, f##_2, f##_4, f##_8}
#define E(n, ib, ni) {#n, ib, ni, F4(n), F4(raw##n)}
static const struct { const char *n; int ib, ni; gfn f[4], raw[4]; } gathers[] = {
    E(dpd, 32, 8), E(dps, 32, 16), E(dpq, 32, 8), E(dpi, 32, 16), E(qpd, 64, 8), E(qps, 64, 8), E(qpq, 64, 8),
    E(qpi, 64, 8), E(siv2df, 32, 2), E(siv2di, 32, 2), E(siv4df, 32, 4), E(siv4di, 32, 4), E(siv4sf, 32, 4),
    E(siv4si, 32, 4), E(siv8sf, 32, 8), E(siv8si, 32, 8), E(div2df, 64, 2), E(div2di, 64, 2), E(div4df, 64, 4),
    E(div4di, 64, 4), E(div4sf, 64, 2), E(div4si, 64, 2), E(div8sf, 64, 4), E(div8si, 64, 4)};
#define ES(n, ib, ni) {#n, ib, ni, F4(s##n), F4(raws##n)}
static const struct { const char *n; int ib, ni; sfn f[4], raw[4]; } scatters[] = {
    ES(dpd, 32, 8), ES(dps, 32, 16), ES(dpq, 32, 8), ES(dpi, 32, 16), ES(qpd, 64, 8), ES(qps, 64, 8),
    ES(qpq, 64, 8), ES(qpi, 64, 8), ES(siv2df, 32, 2), ES(siv2di, 32, 2), ES(siv4df, 32, 4), ES(siv4di, 32, 4),
    ES(siv4sf, 32, 4), ES(siv4si, 32, 4), ES(siv8sf, 32, 8), ES(siv8si, 32, 8), ES(div2df, 64, 2),
    ES(div2di, 64, 2), ES(div4df, 64, 4), ES(div4di, 64, 4), ES(div4sf, 64, 2), ES(div4si, 64, 2),
    ES(div8sf, 64, 4), ES(div8si, 64, 4)};

#define ITERS 300
// Indices and mask of one iteration. Returns the base pointer.
static unsigned char *setup(V *idx, unsigned *mask, int ib, int ni, int scale, int it) {
  unsigned m = (it % 7 == 0) ? 0xFFFF : (it % 7 == 1) ? 0 : (unsigned)rnd();
  int far = (it % 5 == 4) ? ((it & 1) ? 0x20000000 : -0x20000000) : 0;
  for (int i = 0; i < 64; i++)
    idx->b[i] = (uint8_t)rnd();
  for (int i = 0; i < ni; i++) {
    long long k;
    if (m >> i & 1) {
      if (it % 3 == 1) // equal and overlapping elements
        k = (long long)(rnd() % 5) - 2;
      else
        k = ((long long)(rnd() % 0x6000) - 0x3000) / scale; // +-12 KiB around the table
      k += far;
    } else { // never to be touched: 40 KiB away, in a PROT_NONE area
      long long off = (long long)(rnd() % 0x2000) + 0xA000;
      k = ((rnd() & 1) ? off : -off) / scale + far;
      if (ib == 64 && (it & 2))
        k = (long long)rnd();
    }
    if (ib == 32) idx->d[i] = (int32_t)k; else idx->q[i] = k;
  }
  *mask = m;
  return (unsigned char *)((__UINTPTR_TYPE__)tab - (__UINTPTR_TYPE__)((long long)far * scale));
}

int main(void) {
  // none, read-write, none (PROT_READ|PROT_WRITE = 3, MAP_PRIVATE|MAP_ANONYMOUS = 0x22)
  unsigned char *p = mmap(0, 3 * AREA, 0, 0x22, -1, 0);
  if (p == (void *)-1 || mprotect(p + AREA, AREA, 3))
    abort();
  tab = p + AREA + AREA / 2;
  static const int scales[4] = {1, 2, 4, 8};
#ifdef ONLY_SCATTER // for the mutations: a broken gather must not end the program before the scatters
  const unsigned gathers_run = 0;
#else
  const unsigned gathers_run = sizeof gathers / sizeof gathers[0];
#endif
  for (unsigned k = 0; k < gathers_run && k < sizeof gathers / sizeof gathers[0]; k++)
    for (int s = 0; s < 4; s++)
      for (int raw = 0; raw < 2; raw++) {
        uint64_t h = 0xCBF29CE484222325ull;
        rng_state = 0x9E3779B97F4A7C15ull + 31 * k + s;
        for (int i = 0; i < AREA; i++)
          p[AREA + i] = (uint8_t)rnd();
        for (int it = 0; it < ITERS; it++) {
          V idx, src, o;
          unsigned m;
          unsigned char *base = setup(&idx, &m, gathers[k].ib, gathers[k].ni, scales[s], it);
          for (int i = 0; i < 64; i++)
            src.b[i] = (uint8_t)rnd();
          memset(&o, 0, sizeof o);
          (raw ? gathers[k].raw : gathers[k].f)[s](&src, base, &idx, m, &o);
          for (int i = 0; i < 64; i++)
            h = fnv_byte(h, o.b[i]);
        }
        printf("g_%s%s_%d %016llx\n", raw ? "raw_" : "", gathers[k].n, scales[s], (unsigned long long)h);
      }
  for (unsigned k = 0; k < sizeof scatters / sizeof scatters[0]; k++)
    for (int s = 0; s < 4; s++)
      for (int raw = 0; raw < 2; raw++) {
        uint64_t h = 0xCBF29CE484222325ull;
        rng_state = 0x243F6A8885A308D3ull + 31 * k + s;
        for (int i = 0; i < AREA; i++)
          p[AREA + i] = (uint8_t)rnd();
        for (int it = 0; it < ITERS; it++) {
          V idx, data;
          unsigned m;
          unsigned char *base = setup(&idx, &m, scatters[k].ib, scatters[k].ni, scales[s], it);
          for (int i = 0; i < 64; i++)
            data.b[i] = (uint8_t)rnd();
          (raw ? scatters[k].raw : scatters[k].f)[s](base, m, &idx, &data);
          for (int i = -0x3100; i < 0x3100; i += 4) {
            uint32_t w;
            memcpy(&w, tab + i, 4);
            h = (h ^ w) * 0x100000001B3ull;
          }
        }
        printf("s_%s%s_%d %016llx\n", raw ? "raw_" : "", scatters[k].n, scales[s], (unsigned long long)h);
      }
  return 0;
}
