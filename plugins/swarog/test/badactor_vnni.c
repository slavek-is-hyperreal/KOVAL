// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Code written for AVX512-VNNI on a target with AVX-VNNI only. Group badactor.
#include <immintrin.h>
__m128i f128(__m128i s, __m128i a, __m128i b) { return _mm_dpbusd_epi32(s, a, b); }
__m256i f256(__m256i s, __m256i a, __m256i b) { return _mm256_dpwssds_epi32(s, a, b); }
