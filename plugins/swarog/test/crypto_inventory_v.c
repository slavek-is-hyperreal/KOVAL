// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Every intrinsic of vaesintrin.h and vpclmulqdqintrin.h (stage 4 inventory), plus the 128-bit
// AES / PCLMUL ones that stay native on a target without VAES.
#include <immintrin.h>
__m128i f_aesenc(__m128i a, __m128i k) { return _mm_aesenc_si128(a, k); }
__m128i f_clmul(__m128i a, __m128i b) { return _mm_clmulepi64_si128(a, b, 0x01); }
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
