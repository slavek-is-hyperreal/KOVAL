// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Every 128-bit AES-NI / PCLMULQDQ intrinsic of wmmintrin.h (stage 4 inventory).
#include <immintrin.h>
__m128i f_aesenc(__m128i a, __m128i k) { return _mm_aesenc_si128(a, k); }
__m128i f_aesenclast(__m128i a, __m128i k) { return _mm_aesenclast_si128(a, k); }
__m128i f_aesdec(__m128i a, __m128i k) { return _mm_aesdec_si128(a, k); }
__m128i f_aesdeclast(__m128i a, __m128i k) { return _mm_aesdeclast_si128(a, k); }
__m128i f_aesimc(__m128i a) { return _mm_aesimc_si128(a); }
__m128i f_aeskeygenassist(__m128i a) { return _mm_aeskeygenassist_si128(a, 0x1b); }
__m128i f_clmul(__m128i a, __m128i b) { return _mm_clmulepi64_si128(a, b, 0x10); }
