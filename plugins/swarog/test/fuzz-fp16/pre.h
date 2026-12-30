// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Prelude of the generated programs: loads, stores and helpers.
#ifdef __i386__
#define __MM_MALLOC_H
#endif
#include <immintrin.h>
typedef unsigned short u16; typedef unsigned u32; typedef unsigned long long u64;
void *memcpy(void *, const void *, __SIZE_TYPE__);
#define CA2(a, b) a##b
#define CA(a, b) CA2(a, b)
#define P(x) CA(PFX, x)
#define NI __attribute__((noinline)) static
#define SI static inline
typedef __m128h H; typedef __m256h G; typedef __m512h Z; typedef _Float16 h; typedef __bf16 y;
typedef __m128 A; typedef __m256 B; typedef __m512 C; typedef __m512d D; typedef __m128d E; typedef __m128i I; typedef __m256i J; typedef __m512i K; typedef int i; typedef float f; typedef double d; typedef u32 m;
SI u16 hb(h x) { u16 u; memcpy(&u, &x, 2); return u; } SI h mk(u16 u) { h x; memcpy(&x, &u, 2); return x; }
// a NaN that arithmetic made: which one of several is the compiler's choice, and SDE 10.17 has 0 * inf + NaN wrong
#define _mm512_mask_mov_epi16_ph(v) (Z)_mm512_mask_mov_epi16((K)v, _mm512_cmp_ph_mask(v, v, 3), _mm512_set1_epi16(0x7e00))
SI Z cZ(Z v) { return _mm512_mask_mov_epi16_ph(v); }
SI G cG(G v) { return (G)_mm256_mask_mov_epi16((J)v, _mm256_cmp_ph_mask(v, v, 3), _mm256_set1_epi16(0x7e00)); }
SI H cH(H v) { return (H)_mm_mask_mov_epi16((I)v, _mm_cmp_ph_mask(v, v, 3), _mm_set1_epi16(0x7e00)); }
SI h ch(h x) { u16 u = hb(x); return (u & 0x7fff) > 0x7c00 ? mk(0x7e00) : x; }
SI C cC(C v) { return _mm512_mask_mov_ps(v, _mm512_cmp_ps_mask(v, v, 3), _mm512_set1_ps(__builtin_nanf(""))); }
SI f cf(f x) { return x != x ? __builtin_nanf("") : x; }
// scalar values of plain C: no signalling NaN (passing one may quiet it)
SI h sn(i v) { u16 u = (u16)v; return mk((u & 0x7fff) > 0x7c00 ? 0x7e00 : u); }
SI H vset(H v, h s, i k) { v[k & 7] = s; return v; }
SI h vget(Z v, i k) { return ch(v[k & 31]); }
SI h bitabs(h x) { return mk(hb(x) & 0x7fff); } SI h bitneg(h x) { return mk(hb(x) ^ 0x8000); } SI i iszero(h x) { return (hb(x) & 0x7fff) == 0; } SI i small(h x) { return (hb(x) & 0x7c00) == 0; }
NI Z nz(Z a, Z b) { return (Z)_mm512_unpacklo_epi16((K)a, (K)b); } NI H nh(H a, H b) { a[3] = b[4]; return a; } NI h ns(h a, h b) { return a > b ? a : b; }
struct SM { h v; H w; f x; y t; }; NI struct SM sm(h a, H b, y t) { struct SM r = {a, b, 1.f, t}; if (a > 0) r.v = ch(b[2]); return r; }
NI h st7(h a, i b, h c, h dd, h e, h ff, h g, h hh, h ii, h j) { return b & 1 ? j : ii; }
NI void loop(h *restrict o, const h *restrict a, const h *restrict b, i n) { for (i k = 0; k < n; k++) o[k] = a[k] * b[k]; } NI void loop2(h *restrict o, const h *restrict a, const i *restrict b, i n) { for (i k = 0; k < n; k++) o[k] = a[k] + (h)b[k]; } NI f dot(const h *a, const h *b, i n) { f s = 0; for (i k = 0; k < n; k++) s += (f)a[k] * (f)b[k]; return s; }
SI Z lz(Z a, Z b) { Z r; loop((h *)&r, (h *)&a, (h *)&b, 32); return cZ(r); } SI Z lz2(Z a, K b) { Z r; loop2((h *)&r, (h *)&a, (i *)&b, 16); loop2((h *)&r + 16, (h *)&a + 16, (i *)&b, 16); return cZ(r); }
#define LD(t) SI t ld_##t(const void *p) { t r; memcpy(&r, p, sizeof r); return r; } SI void st_##t(void *p, t v) { memcpy(p, &v, sizeof v); }
LD(H) LD(G) LD(Z) LD(A) LD(B) LD(C) LD(D) LD(E) LD(I) LD(J) LD(K) LD(i) LD(m)
SI h ld_h(const void *p) { u16 u; memcpy(&u, p, 2); return sn(u); } SI void st_h(void *p, h v) { u16 u = hb(v); if ((u & 0x7fff) > 0x7c00) u = 0x7e00; memcpy(p, &u, 2); }
SI y ld_y(const void *p) { u16 u; memcpy(&u, p, 2); if (!(u & 0x7f80)) u |= 0x3f80; if ((u & 0x7f80) == 0x7f80) u &= 0xbfff; y r; memcpy(&r, &u, 2); return r; } SI void st_y(void *p, y v) { memcpy(p, &v, 2); }
SI f ld_f(const void *p) { f r; memcpy(&r, p, 4); return cf(r); } SI void st_f(void *p, f v) { v = cf(v); memcpy(p, &v, 4); }
SI d ld_d(const void *p) { d r; memcpy(&r, p, 8); return r != r ? 1.0 : r; } SI void st_d(void *p, d v) { if (v != v) v = 0.5; memcpy(p, &v, 8); }
