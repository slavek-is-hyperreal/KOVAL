// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Every intrinsic of shaintrin.h (stage 4 inventory). SHA512 (sha512intrin.h) is a different extension.
#include <immintrin.h>
__m128i f_sha1rnds4(__m128i a, __m128i b) { return _mm_sha1rnds4_epu32(a, b, 2); }
__m128i f_sha1nexte(__m128i a, __m128i b) { return _mm_sha1nexte_epu32(a, b); }
__m128i f_sha1msg1(__m128i a, __m128i b) { return _mm_sha1msg1_epu32(a, b); }
__m128i f_sha1msg2(__m128i a, __m128i b) { return _mm_sha1msg2_epu32(a, b); }
__m128i f_sha256rnds2(__m128i a, __m128i b, __m128i k) { return _mm_sha256rnds2_epu32(a, b, k); }
__m128i f_sha256msg1(__m128i a, __m128i b) { return _mm_sha256msg1_epu32(a, b); }
__m128i f_sha256msg2(__m128i a, __m128i b) { return _mm_sha256msg2_epu32(a, b); }
