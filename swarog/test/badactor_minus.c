// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Integer AVX2 code for a target "haswell without AVX2". Group badactor.
#include <immintrin.h>
__m256i f(__m256i a, __m256i b) { return _mm256_add_epi32(a, _mm256_sllv_epi32(a, b)); }
