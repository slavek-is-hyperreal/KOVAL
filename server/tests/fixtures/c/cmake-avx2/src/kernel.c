/* SPDX-License-Identifier: 0BSD */
#include <immintrin.h>
#include <stdint.h>

/* AVX2 integer kernel: out[i] = ((a[i] + b[i]) * 3 - (a[i] >> 2)) ^ shuffled bytes,
   then a horizontal combine via permutes. n is a multiple of 8. */
uint32_t kernel_avx2(const int32_t *a, const int32_t *b, int32_t *out, int n) {
    __m256i acc = _mm256_setzero_si256();
    const __m256i three = _mm256_set1_epi32(3);
    const __m256i shuf = _mm256_setr_epi8(3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12,
                                          3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12);
    for (int i = 0; i < n; i += 8) {
        __m256i va = _mm256_loadu_si256((const __m256i *)(a + i));
        __m256i vb = _mm256_loadu_si256((const __m256i *)(b + i));
        __m256i s = _mm256_add_epi32(va, vb);
        __m256i m = _mm256_mullo_epi32(s, three);
        __m256i d = _mm256_sub_epi32(m, _mm256_srai_epi32(va, 2));
        __m256i x = _mm256_xor_si256(d, _mm256_shuffle_epi8(vb, shuf));
        __m256i mx = _mm256_max_epi32(x, _mm256_sllv_epi32(va, _mm256_set1_epi32(1)));
        _mm256_storeu_si256((__m256i *)(out + i), mx);
        acc = _mm256_add_epi32(acc, _mm256_permutevar8x32_epi32(mx, _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0)));
    }
    __m128i lo = _mm256_castsi256_si128(acc), hi = _mm256_extracti128_si256(acc, 1);
    __m128i s4 = _mm_add_epi32(lo, hi);
    uint32_t r = 0;
    int32_t t[4];
    _mm_storeu_si128((__m128i *)t, s4);
    for (int k = 0; k < 4; k++) r += (uint32_t)t[k];
    return r;
}
