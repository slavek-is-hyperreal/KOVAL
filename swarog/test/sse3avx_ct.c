// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Variable shuffles of group sse3avx whose native instruction is constant time: the lowered
// code must not use the control as an address or in a branch (swarog-ct-check analyses the
// functions named swarog_ct_probe_*).
#include <immintrin.h>
#define PROBE __attribute__((noinline))
PROBE __m128 swarog_ct_probe_permilps(__m128 a, __m128i c) { return _mm_permutevar_ps(a, c); }
PROBE __m128d swarog_ct_probe_permilpd(__m128d a, __m128i c) { return _mm_permutevar_pd(a, c); }
PROBE __m256 swarog_ct_probe_permilps256(__m256 a, __m256i c) { return _mm256_permutevar_ps(a, c); }
PROBE __m256d swarog_ct_probe_permilpd256(__m256d a, __m256i c) { return _mm256_permutevar_pd(a, c); }
PROBE __m64 swarog_ct_probe_pshufb_mm(__m64 a, __m64 s) { return _mm_shuffle_pi8(a, s); }
