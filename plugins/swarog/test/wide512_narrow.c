// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The AVX-512 narrowing moves (vpmov, vpmovs, vpmovus) in every size pair and
// width: register forms (merge and zero masking), and masked stores, which are
// tested at the end of a page followed by an inaccessible one: the highest
// selected element ends at the boundary, so a write of an unselected element
// above it faults, and the bytes below are checked to be untouched.
#include "wide512_common.h"
#ifdef SWAROG_NOLIBC
void *mmap(void *, __SIZE_TYPE__, int, int, int, long);
int mprotect(void *, __SIZE_TYPE__, int);
#define PROT_NONE 0
#define PROT_READ 1
#define PROT_WRITE 2
#define MAP_PRIVATE 2
#define MAP_ANONYMOUS 32
#else
#include <sys/mman.h>
#endif
OP(r_cvt_epi16_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi16_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi16_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi16_epi8(a); STORE(r);
}
OP(m_cvt_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi16_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi16_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi16_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvt_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi16_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvt_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi16_epi8(a); STORE(r);
}
OP(m_cvt_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi16_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvt_epi16_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtepi16_epi8(s, (__mmask32)k, a); STORE(r);
}
OP(z_cvt_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtepi16_epi8((__mmask32)k, a); STORE(r);
}
OP(u_cvt_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtepi16_epi8(a); STORE(r);
}
OP(m_cvt_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi16_storeu_epi8(o, (__mmask32)k, a);
}
OP(r_cvts_epi16_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi16_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi16_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi16_epi8(a); STORE(r);
}
OP(m_cvts_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi16_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi16_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi16_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvts_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi16_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvts_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi16_epi8(a); STORE(r);
}
OP(m_cvts_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi16_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvts_epi16_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtsepi16_epi8(s, (__mmask32)k, a); STORE(r);
}
OP(z_cvts_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtsepi16_epi8((__mmask32)k, a); STORE(r);
}
OP(u_cvts_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtsepi16_epi8(a); STORE(r);
}
OP(m_cvts_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi16_storeu_epi8(o, (__mmask32)k, a);
}
OP(r_cvtus_epi16_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi16_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi16_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi16_epi8(a); STORE(r);
}
OP(m_cvtus_epi16_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi16_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi16_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi16_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvtus_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi16_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvtus_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi16_epi8(a); STORE(r);
}
OP(m_cvtus_epi16_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi16_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvtus_epi16_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtusepi16_epi8(s, (__mmask32)k, a); STORE(r);
}
OP(z_cvtus_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtusepi16_epi8((__mmask32)k, a); STORE(r);
}
OP(u_cvtus_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtusepi16_epi8(a); STORE(r);
}
OP(m_cvtus_epi16_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi16_storeu_epi8(o, (__mmask32)k, a);
}
OP(r_cvt_epi32_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi32_epi8(a); STORE(r);
}
OP(m_cvt_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi32_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi32_epi8(a); STORE(r);
}
OP(m_cvt_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi32_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtepi32_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvt_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtepi32_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvt_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtepi32_epi8(a); STORE(r);
}
OP(m_cvt_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi32_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvts_epi32_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi32_epi8(a); STORE(r);
}
OP(m_cvts_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi32_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi32_epi8(a); STORE(r);
}
OP(m_cvts_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi32_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtsepi32_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvts_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtsepi32_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvts_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtsepi32_epi8(a); STORE(r);
}
OP(m_cvts_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi32_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvtus_epi32_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi32_epi8(a); STORE(r);
}
OP(m_cvtus_epi32_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi32_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi32_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi32_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi32_epi8(a); STORE(r);
}
OP(m_cvtus_epi32_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi32_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi32_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtusepi32_epi8(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtusepi32_epi8((__mmask16)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtusepi32_epi8(a); STORE(r);
}
OP(m_cvtus_epi32_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi32_storeu_epi8(o, (__mmask16)k, a);
}
OP(r_cvt_epi32_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi32_epi16(a); STORE(r);
}
OP(m_cvt_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvt_epi32_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi32_epi16(a); STORE(r);
}
OP(m_cvt_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvt_epi32_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtepi32_epi16(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvt_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtepi32_epi16((__mmask16)k, a); STORE(r);
}
OP(u_cvt_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtepi32_epi16(a); STORE(r);
}
OP(m_cvt_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi32_storeu_epi16(o, (__mmask16)k, a);
}
OP(r_cvts_epi32_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi32_epi16(a); STORE(r);
}
OP(m_cvts_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvts_epi32_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi32_epi16(a); STORE(r);
}
OP(m_cvts_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvts_epi32_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtsepi32_epi16(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvts_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtsepi32_epi16((__mmask16)k, a); STORE(r);
}
OP(u_cvts_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtsepi32_epi16(a); STORE(r);
}
OP(m_cvts_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi32_storeu_epi16(o, (__mmask16)k, a);
}
OP(r_cvtus_epi32_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi32_epi16(a); STORE(r);
}
OP(m_cvtus_epi32_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvtus_epi32_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi32_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi32_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi32_epi16(a); STORE(r);
}
OP(m_cvtus_epi32_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi32_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvtus_epi32_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtusepi32_epi16(s, (__mmask16)k, a); STORE(r);
}
OP(z_cvtus_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtusepi32_epi16((__mmask16)k, a); STORE(r);
}
OP(u_cvtus_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtusepi32_epi16(a); STORE(r);
}
OP(m_cvtus_epi32_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi32_storeu_epi16(o, (__mmask16)k, a);
}
OP(r_cvt_epi64_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi64_epi8(a); STORE(r);
}
OP(m_cvt_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi64_epi8(a); STORE(r);
}
OP(m_cvt_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtepi64_epi8(a); STORE(r);
}
OP(m_cvt_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi64_epi8(a); STORE(r);
}
OP(m_cvts_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi64_epi8(a); STORE(r);
}
OP(m_cvts_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtsepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtsepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtsepi64_epi8(a); STORE(r);
}
OP(m_cvts_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi8_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi64_epi8(a); STORE(r);
}
OP(m_cvtus_epi64_epi8_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi8_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi64_epi8(a); STORE(r);
}
OP(m_cvtus_epi64_epi8_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi8_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtusepi64_epi8(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtusepi64_epi8((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtusepi64_epi8(a); STORE(r);
}
OP(m_cvtus_epi64_epi8_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi64_storeu_epi8(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi64_epi16(a); STORE(r);
}
OP(m_cvt_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi64_epi16(a); STORE(r);
}
OP(m_cvt_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtepi64_epi16(a); STORE(r);
}
OP(m_cvt_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi64_epi16(a); STORE(r);
}
OP(m_cvts_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi64_epi16(a); STORE(r);
}
OP(m_cvts_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtsepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtsepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtsepi64_epi16(a); STORE(r);
}
OP(m_cvts_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi16_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi64_epi16(a); STORE(r);
}
OP(m_cvtus_epi64_epi16_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi16_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi64_epi16(a); STORE(r);
}
OP(m_cvtus_epi64_epi16_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi16_512) {
  LOAD(__m512i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm512_mask_cvtusepi64_epi16(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm512_maskz_cvtusepi64_epi16((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm512_cvtusepi64_epi16(a); STORE(r);
}
OP(m_cvtus_epi64_epi16_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi64_storeu_epi16(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi32_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtepi64_epi32(a); STORE(r);
}
OP(m_cvt_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi32_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtepi64_epi32(a); STORE(r);
}
OP(m_cvt_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvt_epi64_epi32_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvt_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvt_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtepi64_epi32(a); STORE(r);
}
OP(m_cvt_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi32_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtsepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtsepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtsepi64_epi32(a); STORE(r);
}
OP(m_cvts_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtsepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi32_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtsepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtsepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtsepi64_epi32(a); STORE(r);
}
OP(m_cvts_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtsepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvts_epi64_epi32_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtsepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvts_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtsepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvts_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtsepi64_epi32(a); STORE(r);
}
OP(m_cvts_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtsepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi32_128) {
  LOAD(__m128i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm_mask_cvtusepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm_maskz_cvtusepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm_cvtusepi64_epi32(a); STORE(r);
}
OP(m_cvtus_epi64_epi32_128) {
  LOAD(__m128i, a, pa); (void)pb; (void)pc;
  _mm_mask_cvtusepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi32_256) {
  LOAD(__m256i, a, pa); LOAD(__m128i, s, pc); (void)pb;
  __m128i r = _mm256_mask_cvtusepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  __m128i r = _mm256_maskz_cvtusepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc; (void)k;
  __m128i r = _mm256_cvtusepi64_epi32(a); STORE(r);
}
OP(m_cvtus_epi64_epi32_256) {
  LOAD(__m256i, a, pa); (void)pb; (void)pc;
  _mm256_mask_cvtusepi64_storeu_epi32(o, (__mmask8)k, a);
}
OP(r_cvtus_epi64_epi32_512) {
  LOAD(__m512i, a, pa); LOAD(__m256i, s, pc); (void)pb;
  __m256i r = _mm512_mask_cvtusepi64_epi32(s, (__mmask8)k, a); STORE(r);
}
OP(z_cvtus_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  __m256i r = _mm512_maskz_cvtusepi64_epi32((__mmask8)k, a); STORE(r);
}
OP(u_cvtus_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc; (void)k;
  __m256i r = _mm512_cvtusepi64_epi32(a); STORE(r);
}
OP(m_cvtus_epi64_epi32_512) {
  LOAD(__m512i, a, pa); (void)pb; (void)pc;
  _mm512_mask_cvtusepi64_storeu_epi32(o, (__mmask8)k, a);
}
#define E(n) {#n, n}
static const struct op REG[] = {
    E(r_cvt_epi16_epi8_128),
    E(z_cvt_epi16_epi8_128),
    E(u_cvt_epi16_epi8_128),
    E(r_cvt_epi16_epi8_256),
    E(z_cvt_epi16_epi8_256),
    E(u_cvt_epi16_epi8_256),
    E(r_cvt_epi16_epi8_512),
    E(z_cvt_epi16_epi8_512),
    E(u_cvt_epi16_epi8_512),
    E(r_cvts_epi16_epi8_128),
    E(z_cvts_epi16_epi8_128),
    E(u_cvts_epi16_epi8_128),
    E(r_cvts_epi16_epi8_256),
    E(z_cvts_epi16_epi8_256),
    E(u_cvts_epi16_epi8_256),
    E(r_cvts_epi16_epi8_512),
    E(z_cvts_epi16_epi8_512),
    E(u_cvts_epi16_epi8_512),
    E(r_cvtus_epi16_epi8_128),
    E(z_cvtus_epi16_epi8_128),
    E(u_cvtus_epi16_epi8_128),
    E(r_cvtus_epi16_epi8_256),
    E(z_cvtus_epi16_epi8_256),
    E(u_cvtus_epi16_epi8_256),
    E(r_cvtus_epi16_epi8_512),
    E(z_cvtus_epi16_epi8_512),
    E(u_cvtus_epi16_epi8_512),
    E(r_cvt_epi32_epi8_128),
    E(z_cvt_epi32_epi8_128),
    E(u_cvt_epi32_epi8_128),
    E(r_cvt_epi32_epi8_256),
    E(z_cvt_epi32_epi8_256),
    E(u_cvt_epi32_epi8_256),
    E(r_cvt_epi32_epi8_512),
    E(z_cvt_epi32_epi8_512),
    E(u_cvt_epi32_epi8_512),
    E(r_cvts_epi32_epi8_128),
    E(z_cvts_epi32_epi8_128),
    E(u_cvts_epi32_epi8_128),
    E(r_cvts_epi32_epi8_256),
    E(z_cvts_epi32_epi8_256),
    E(u_cvts_epi32_epi8_256),
    E(r_cvts_epi32_epi8_512),
    E(z_cvts_epi32_epi8_512),
    E(u_cvts_epi32_epi8_512),
    E(r_cvtus_epi32_epi8_128),
    E(z_cvtus_epi32_epi8_128),
    E(u_cvtus_epi32_epi8_128),
    E(r_cvtus_epi32_epi8_256),
    E(z_cvtus_epi32_epi8_256),
    E(u_cvtus_epi32_epi8_256),
    E(r_cvtus_epi32_epi8_512),
    E(z_cvtus_epi32_epi8_512),
    E(u_cvtus_epi32_epi8_512),
    E(r_cvt_epi32_epi16_128),
    E(z_cvt_epi32_epi16_128),
    E(u_cvt_epi32_epi16_128),
    E(r_cvt_epi32_epi16_256),
    E(z_cvt_epi32_epi16_256),
    E(u_cvt_epi32_epi16_256),
    E(r_cvt_epi32_epi16_512),
    E(z_cvt_epi32_epi16_512),
    E(u_cvt_epi32_epi16_512),
    E(r_cvts_epi32_epi16_128),
    E(z_cvts_epi32_epi16_128),
    E(u_cvts_epi32_epi16_128),
    E(r_cvts_epi32_epi16_256),
    E(z_cvts_epi32_epi16_256),
    E(u_cvts_epi32_epi16_256),
    E(r_cvts_epi32_epi16_512),
    E(z_cvts_epi32_epi16_512),
    E(u_cvts_epi32_epi16_512),
    E(r_cvtus_epi32_epi16_128),
    E(z_cvtus_epi32_epi16_128),
    E(u_cvtus_epi32_epi16_128),
    E(r_cvtus_epi32_epi16_256),
    E(z_cvtus_epi32_epi16_256),
    E(u_cvtus_epi32_epi16_256),
    E(r_cvtus_epi32_epi16_512),
    E(z_cvtus_epi32_epi16_512),
    E(u_cvtus_epi32_epi16_512),
    E(r_cvt_epi64_epi8_128),
    E(z_cvt_epi64_epi8_128),
    E(u_cvt_epi64_epi8_128),
    E(r_cvt_epi64_epi8_256),
    E(z_cvt_epi64_epi8_256),
    E(u_cvt_epi64_epi8_256),
    E(r_cvt_epi64_epi8_512),
    E(z_cvt_epi64_epi8_512),
    E(u_cvt_epi64_epi8_512),
    E(r_cvts_epi64_epi8_128),
    E(z_cvts_epi64_epi8_128),
    E(u_cvts_epi64_epi8_128),
    E(r_cvts_epi64_epi8_256),
    E(z_cvts_epi64_epi8_256),
    E(u_cvts_epi64_epi8_256),
    E(r_cvts_epi64_epi8_512),
    E(z_cvts_epi64_epi8_512),
    E(u_cvts_epi64_epi8_512),
    E(r_cvtus_epi64_epi8_128),
    E(z_cvtus_epi64_epi8_128),
    E(u_cvtus_epi64_epi8_128),
    E(r_cvtus_epi64_epi8_256),
    E(z_cvtus_epi64_epi8_256),
    E(u_cvtus_epi64_epi8_256),
    E(r_cvtus_epi64_epi8_512),
    E(z_cvtus_epi64_epi8_512),
    E(u_cvtus_epi64_epi8_512),
    E(r_cvt_epi64_epi16_128),
    E(z_cvt_epi64_epi16_128),
    E(u_cvt_epi64_epi16_128),
    E(r_cvt_epi64_epi16_256),
    E(z_cvt_epi64_epi16_256),
    E(u_cvt_epi64_epi16_256),
    E(r_cvt_epi64_epi16_512),
    E(z_cvt_epi64_epi16_512),
    E(u_cvt_epi64_epi16_512),
    E(r_cvts_epi64_epi16_128),
    E(z_cvts_epi64_epi16_128),
    E(u_cvts_epi64_epi16_128),
    E(r_cvts_epi64_epi16_256),
    E(z_cvts_epi64_epi16_256),
    E(u_cvts_epi64_epi16_256),
    E(r_cvts_epi64_epi16_512),
    E(z_cvts_epi64_epi16_512),
    E(u_cvts_epi64_epi16_512),
    E(r_cvtus_epi64_epi16_128),
    E(z_cvtus_epi64_epi16_128),
    E(u_cvtus_epi64_epi16_128),
    E(r_cvtus_epi64_epi16_256),
    E(z_cvtus_epi64_epi16_256),
    E(u_cvtus_epi64_epi16_256),
    E(r_cvtus_epi64_epi16_512),
    E(z_cvtus_epi64_epi16_512),
    E(u_cvtus_epi64_epi16_512),
    E(r_cvt_epi64_epi32_128),
    E(z_cvt_epi64_epi32_128),
    E(u_cvt_epi64_epi32_128),
    E(r_cvt_epi64_epi32_256),
    E(z_cvt_epi64_epi32_256),
    E(u_cvt_epi64_epi32_256),
    E(r_cvt_epi64_epi32_512),
    E(z_cvt_epi64_epi32_512),
    E(u_cvt_epi64_epi32_512),
    E(r_cvts_epi64_epi32_128),
    E(z_cvts_epi64_epi32_128),
    E(u_cvts_epi64_epi32_128),
    E(r_cvts_epi64_epi32_256),
    E(z_cvts_epi64_epi32_256),
    E(u_cvts_epi64_epi32_256),
    E(r_cvts_epi64_epi32_512),
    E(z_cvts_epi64_epi32_512),
    E(u_cvts_epi64_epi32_512),
    E(r_cvtus_epi64_epi32_128),
    E(z_cvtus_epi64_epi32_128),
    E(u_cvtus_epi64_epi32_128),
    E(r_cvtus_epi64_epi32_256),
    E(z_cvtus_epi64_epi32_256),
    E(u_cvtus_epi64_epi32_256),
    E(r_cvtus_epi64_epi32_512),
    E(z_cvtus_epi64_epi32_512),
    E(u_cvtus_epi64_epi32_512)};
static const struct { struct op op; int n, size; } MEM[] = {
    {E(m_cvt_epi16_epi8_128), 8, 1},
    {E(m_cvt_epi16_epi8_256), 16, 1},
    {E(m_cvt_epi16_epi8_512), 32, 1},
    {E(m_cvts_epi16_epi8_128), 8, 1},
    {E(m_cvts_epi16_epi8_256), 16, 1},
    {E(m_cvts_epi16_epi8_512), 32, 1},
    {E(m_cvtus_epi16_epi8_128), 8, 1},
    {E(m_cvtus_epi16_epi8_256), 16, 1},
    {E(m_cvtus_epi16_epi8_512), 32, 1},
    {E(m_cvt_epi32_epi8_128), 4, 1},
    {E(m_cvt_epi32_epi8_256), 8, 1},
    {E(m_cvt_epi32_epi8_512), 16, 1},
    {E(m_cvts_epi32_epi8_128), 4, 1},
    {E(m_cvts_epi32_epi8_256), 8, 1},
    {E(m_cvts_epi32_epi8_512), 16, 1},
    {E(m_cvtus_epi32_epi8_128), 4, 1},
    {E(m_cvtus_epi32_epi8_256), 8, 1},
    {E(m_cvtus_epi32_epi8_512), 16, 1},
    {E(m_cvt_epi32_epi16_128), 4, 2},
    {E(m_cvt_epi32_epi16_256), 8, 2},
    {E(m_cvt_epi32_epi16_512), 16, 2},
    {E(m_cvts_epi32_epi16_128), 4, 2},
    {E(m_cvts_epi32_epi16_256), 8, 2},
    {E(m_cvts_epi32_epi16_512), 16, 2},
    {E(m_cvtus_epi32_epi16_128), 4, 2},
    {E(m_cvtus_epi32_epi16_256), 8, 2},
    {E(m_cvtus_epi32_epi16_512), 16, 2},
    {E(m_cvt_epi64_epi8_128), 2, 1},
    {E(m_cvt_epi64_epi8_256), 4, 1},
    {E(m_cvt_epi64_epi8_512), 8, 1},
    {E(m_cvts_epi64_epi8_128), 2, 1},
    {E(m_cvts_epi64_epi8_256), 4, 1},
    {E(m_cvts_epi64_epi8_512), 8, 1},
    {E(m_cvtus_epi64_epi8_128), 2, 1},
    {E(m_cvtus_epi64_epi8_256), 4, 1},
    {E(m_cvtus_epi64_epi8_512), 8, 1},
    {E(m_cvt_epi64_epi16_128), 2, 2},
    {E(m_cvt_epi64_epi16_256), 4, 2},
    {E(m_cvt_epi64_epi16_512), 8, 2},
    {E(m_cvts_epi64_epi16_128), 2, 2},
    {E(m_cvts_epi64_epi16_256), 4, 2},
    {E(m_cvts_epi64_epi16_512), 8, 2},
    {E(m_cvtus_epi64_epi16_128), 2, 2},
    {E(m_cvtus_epi64_epi16_256), 4, 2},
    {E(m_cvtus_epi64_epi16_512), 8, 2},
    {E(m_cvt_epi64_epi32_128), 2, 4},
    {E(m_cvt_epi64_epi32_256), 4, 4},
    {E(m_cvt_epi64_epi32_512), 8, 4},
    {E(m_cvts_epi64_epi32_128), 2, 4},
    {E(m_cvts_epi64_epi32_256), 4, 4},
    {E(m_cvts_epi64_epi32_512), 8, 4},
    {E(m_cvtus_epi64_epi32_128), 2, 4},
    {E(m_cvtus_epi64_epi32_256), 4, 4},
    {E(m_cvtus_epi64_epi32_512), 8, 4}};

int main(void) {
#ifndef SWAROG_NOLIBC
  setvbuf(stdout, 0, _IOLBF, 0); // keep the lines before a fault
#endif
  for (unsigned t = 0; t < sizeof REG / sizeof REG[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (int it = 0; it < 600; it++) {
      uint8_t a[64], c[64], o[64] = {0};
      fill_mix(a);
      fill_random(c);
      uint64_t k = it % 8 == 0 ? ~0ull : it % 8 == 1 ? 0 : rnd();
      REG[t].fn(a, 0, c, k, o);
      h = fnv_buf(h, o, 64);
    }
    printf("%s %016llx\n", REG[t].name, (unsigned long long)h);
  }
  uint8_t *page = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (page == (void *)-1 || mprotect(page + 4096, 4096, PROT_NONE)) {
    printf("mmap failed\n");
    return 1;
  }
  for (unsigned t = 0; t < sizeof MEM / sizeof MEM[0]; t++) {
    uint64_t h = 0xcbf29ce484222325ull;
    int n = MEM[t].n, size = MEM[t].size;
    for (int it = 0; it < 600; it++) {
      uint8_t a[64];
      fill_mix(a);
      uint64_t k = it % 8 == 0 ? ~0ull : it % 8 == 1 ? 0 : it % 8 == 2 ? 1ull << (rnd() % n) : rnd();
      if (it % 8 == 3)
        k &= rnd() & rnd();
      int top = 0; // one past the highest selected element
      for (int i = 0; i < n; i++)
        if (k >> i & 1)
          top = i + 1;
      uint8_t *p = page + 4096 - top * size;
      for (int i = 3904; i < 4096; i++)
        page[i] = (uint8_t)(i * 7 + it);
      MEM[t].op.fn(a, 0, 0, k, p);
      h = fnv_buf(h, page + 3904, 192);
    }
    printf("%s %016llx\n", MEM[t].op.name, (unsigned long long)h);
  }
  return 0;
}
