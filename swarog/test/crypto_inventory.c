// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Stage 4 inventory: all of wmmintrin.h (AES, PCLMUL), shaintrin.h, vaesintrin.h, vpclmulqdqintrin.h.
// Build with -maes -mpclmul -msha -mvaes -mvpclmulqdq -mavx512f -mssse3 -msse4.1.
#include <immintrin.h>
__m128i f_aesenc(__m128i a, __m128i k) { return _mm_aesenc_si128(a, k); }
__m128i f_aesenclast(__m128i a, __m128i k) { return _mm_aesenclast_si128(a, k); }
__m128i f_aesdec(__m128i a, __m128i k) { return _mm_aesdec_si128(a, k); }
__m128i f_aesdeclast(__m128i a, __m128i k) { return _mm_aesdeclast_si128(a, k); }
__m128i f_aesimc(__m128i a) { return _mm_aesimc_si128(a); }
__m128i f_aeskeygenassist(__m128i a) { return _mm_aeskeygenassist_si128(a, 0x1b); }
__m128i f_clmul(__m128i a, __m128i b) { return _mm_clmulepi64_si128(a, b, 0x10); }
__m128i f_sha1rnds4(__m128i a, __m128i b) { return _mm_sha1rnds4_epu32(a, b, 2); }
__m128i f_sha1nexte(__m128i a, __m128i b) { return _mm_sha1nexte_epu32(a, b); }
__m128i f_sha1msg1(__m128i a, __m128i b) { return _mm_sha1msg1_epu32(a, b); }
__m128i f_sha1msg2(__m128i a, __m128i b) { return _mm_sha1msg2_epu32(a, b); }
__m128i f_sha256rnds2(__m128i a, __m128i b, __m128i k) { return _mm_sha256rnds2_epu32(a, b, k); }
__m128i f_sha256msg1(__m128i a, __m128i b) { return _mm_sha256msg1_epu32(a, b); }
__m128i f_sha256msg2(__m128i a, __m128i b) { return _mm_sha256msg2_epu32(a, b); }
__m256i f_enc256(__m256i a, __m256i k) { return _mm256_aesenc_epi128(a, k); }
__m256i f_enclast256(__m256i a, __m256i k) { return _mm256_aesenclast_epi128(a, k); }
__m256i f_dec256(__m256i a, __m256i k) { return _mm256_aesdec_epi128(a, k); }
__m256i f_declast256(__m256i a, __m256i k) { return _mm256_aesdeclast_epi128(a, k); }
__m256i f_clmul256(__m256i a, __m256i b) { return _mm256_clmulepi64_epi128(a, b, 0x11); }
#ifdef __AVX512F__
__m512i f_enc512(__m512i a, __m512i k) { return _mm512_aesenc_epi128(a, k); }
__m512i f_enclast512(__m512i a, __m512i k) { return _mm512_aesenclast_epi128(a, k); }
__m512i f_dec512(__m512i a, __m512i k) { return _mm512_aesdec_epi128(a, k); }
__m512i f_declast512(__m512i a, __m512i k) { return _mm512_aesdeclast_epi128(a, k); }
__m512i f_clmul512(__m512i a, __m512i b) { return _mm512_clmulepi64_epi128(a, b, 0x00); }
#endif
