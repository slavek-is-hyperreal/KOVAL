// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Variable shuffles whose native instruction is constant time (pshufb, vpermd, vpermps): the
// lowered code must not use the index as an address or in a branch. The constant-time checker
// (swarog-ct-check) analyses the functions named swarog_ct_probe_*; run-tests.sh also looks at
// their machine code.
#include <immintrin.h>
#define PROBE __attribute__((noinline))
PROBE __m128i swarog_ct_probe_pshufb(__m128i a, __m128i s) { return _mm_shuffle_epi8(a, s); }
PROBE __m256i swarog_ct_probe_pshufb256(__m256i a, __m256i s) { return _mm256_shuffle_epi8(a, s); }
PROBE __m256i swarog_ct_probe_permd(__m256i a, __m256i i) { return _mm256_permutevar8x32_epi32(a, i); }
PROBE __m256 swarog_ct_probe_permps(__m256 a, __m256i i) { return _mm256_permutevar8x32_ps(a, i); }
// A public table indexed by secret data, as in a vector-permute AES: inlined, the old code read the table itself.
static const unsigned char T[16] __attribute__((aligned(16))) = {3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 0x80};
PROBE __m128i swarog_ct_probe_table(__m128i s) { return _mm_shuffle_epi8(_mm_load_si128((const __m128i *)T), s); }
