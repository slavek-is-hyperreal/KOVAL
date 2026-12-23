// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Constant-time probes of the GFNI and IFMA lowerings (group intext, run from group ct): the
// native instructions are constant time and crypto code relies on that. swarog-ct-check
// analyses the functions named swarog_ct_probe_* right after the pass and after -O2, and the
// group looks at their machine code (no conditional jump, no indexed memory operand).
#include <immintrin.h>
#define PROBE __attribute__((noinline))
PROBE __m128i swarog_ct_probe_mul128(__m128i a, __m128i b) { return _mm_gf2p8mul_epi8(a, b); }
PROBE __m128i swarog_ct_probe_affine128(__m128i x, __m128i m) { return _mm_gf2p8affine_epi64_epi8(x, m, 0x63); }
PROBE __m128i swarog_ct_probe_affineinv128(__m128i x, __m128i m) { return _mm_gf2p8affineinv_epi64_epi8(x, m, 0x63); }
PROBE __m128i swarog_ct_probe_lo128(__m128i a, __m128i b, __m128i c) { return _mm_madd52lo_epu64(a, b, c); }
PROBE __m128i swarog_ct_probe_hi128(__m128i a, __m128i b, __m128i c) { return _mm_madd52hi_epu64(a, b, c); }
PROBE __m256i swarog_ct_probe_mul256(__m256i a, __m256i b) { return _mm256_gf2p8mul_epi8(a, b); }
PROBE __m256i swarog_ct_probe_affine256(__m256i x, __m256i m) { return _mm256_gf2p8affine_epi64_epi8(x, m, 0x63); }
PROBE __m256i swarog_ct_probe_affineinv256(__m256i x, __m256i m) { return _mm256_gf2p8affineinv_epi64_epi8(x, m, 0x63); }
PROBE __m256i swarog_ct_probe_lo256(__m256i a, __m256i b, __m256i c) { return _mm256_madd52lo_epu64(a, b, c); }
PROBE __m256i swarog_ct_probe_hi256(__m256i a, __m256i b, __m256i c) { return _mm256_madd52hi_epu64(a, b, c); }
PROBE __m512i swarog_ct_probe_mul512(__m512i a, __m512i b) { return _mm512_gf2p8mul_epi8(a, b); }
PROBE __m512i swarog_ct_probe_affine512(__m512i x, __m512i m) { return _mm512_gf2p8affine_epi64_epi8(x, m, 0x63); }
PROBE __m512i swarog_ct_probe_affineinv512(__m512i x, __m512i m) { return _mm512_gf2p8affineinv_epi64_epi8(x, m, 0x63); }
PROBE __m512i swarog_ct_probe_lo512(__m512i a, __m512i b, __m512i c) { return _mm512_madd52lo_epu64(a, b, c); }
PROBE __m512i swarog_ct_probe_hi512(__m512i a, __m512i b, __m512i c) { return _mm512_madd52hi_epu64(a, b, c); }
#ifdef CT_HASH
PROBE __m256i swarog_ct_probe_sha512msg1(__m256i a, __m128i b) { return _mm256_sha512msg1_epi64(a, b); }
PROBE __m256i swarog_ct_probe_sha512msg2(__m256i a, __m256i b) { return _mm256_sha512msg2_epi64(a, b); }
PROBE __m256i swarog_ct_probe_sha512rnds2(__m256i a, __m256i b, __m128i k) { return _mm256_sha512rnds2_epi64(a, b, k); }
PROBE __m128i swarog_ct_probe_sm3msg1(__m128i a, __m128i b, __m128i c) { return _mm_sm3msg1_epi32(a, b, c); }
PROBE __m128i swarog_ct_probe_sm3msg2(__m128i a, __m128i b, __m128i c) { return _mm_sm3msg2_epi32(a, b, c); }
PROBE __m128i swarog_ct_probe_sm3rnds2(__m128i a, __m128i b, __m128i c) { return _mm_sm3rnds2_epi32(a, b, c, 34); }
PROBE __m128i swarog_ct_probe_sm4key(__m128i a, __m128i b) { return _mm_sm4key4_epi32(a, b); }
PROBE __m128i swarog_ct_probe_sm4rnds(__m128i a, __m128i b) { return _mm_sm4rnds4_epi32(a, b); }
PROBE __m256i swarog_ct_probe_sm4rnds256(__m256i a, __m256i b) { return _mm256_sm4rnds4_epi32(a, b); }
#endif
