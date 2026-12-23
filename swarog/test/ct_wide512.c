// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// 512-bit variable shuffles, compress and expand, whose native instructions are
// constant time: the lowered code must not use an index or a mask as an address or
// in a branch. Checked like ct_shuffle.c (swarog-ct-check and the machine code).
#include <immintrin.h>
#define PROBE __attribute__((noinline))
PROBE __m512i swarog_ct_probe_pshufb512(__m512i a, __m512i s) { return _mm512_shuffle_epi8(a, s); }
PROBE __m512i swarog_ct_probe_permw512(__m512i a, __m512i i) { return _mm512_permutexvar_epi16(i, a); }
PROBE __m512i swarog_ct_probe_permd512(__m512i a, __m512i i) { return _mm512_permutexvar_epi32(i, a); }
PROBE __m512i swarog_ct_probe_permq512(__m512i a, __m512i i) { return _mm512_permutexvar_epi64(i, a); }
PROBE __m512i swarog_ct_probe_perm2w(__m512i a, __m512i i, __m512i b) { return _mm512_permutex2var_epi16(a, i, b); }
PROBE __m512i swarog_ct_probe_perm2d(__m512i a, __m512i i, __m512i b) { return _mm512_permutex2var_epi32(a, i, b); }
PROBE __m512 swarog_ct_probe_permil(__m512 a, __m512i i) { return _mm512_permutevar_ps(a, i); }
PROBE __m512i swarog_ct_probe_compress(__m512i a, __m512i p, unsigned short m) { return _mm512_mask_compress_epi32(p, m, a); }
PROBE __m512i swarog_ct_probe_expand(__m512i a, __m512i p, unsigned short m) { return _mm512_mask_expand_epi32(p, m, a); }
PROBE __m512i swarog_ct_probe_compressb(__m512i a, __m512i p, __mmask64 m) { return _mm512_mask_compress_epi8(p, m, a); }
PROBE __m512i swarog_ct_probe_expandb(__m512i a, __m512i p, __mmask64 m) { return _mm512_mask_expand_epi8(p, m, a); }
PROBE __m512i swarog_ct_probe_expandw(__m512i a, __m512i p, __mmask32 m) { return _mm512_mask_expand_epi16(p, m, a); }
