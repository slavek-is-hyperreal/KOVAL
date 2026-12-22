/* SPDX-License-Identifier: 0BSD
 * Run-time dispatch: an AVX2 version chosen by CPUID. Koval cannot prove the
 * guard in a 32-bit binary, so SWARog lowers the intrinsics; with ASM_AVX
 * (hand-written assembly, which nothing lowers) the build must be refused. */
#include <immintrin.h>
#include <stdio.h>

__attribute__((target("avx2"))) static int sum_avx2(const int *p) {
    __m256i v = _mm256_loadu_si256((const __m256i *)p);
    v = _mm256_add_epi32(v, v);
#ifdef ASM_AVX
    __asm__ volatile("vzeroupper");
#endif
    int out[8];
    _mm256_storeu_si256((__m256i *)out, v);
    int s = 0;
    for (int i = 0; i < 8; i++) s += out[i];
    return s;
}

static int sum_plain(const int *p) {
    int s = 0;
    for (int i = 0; i < 8; i++) s += 2 * p[i];
    return s;
}

int main(void) {
    static volatile int in[8] = {1, 2, 3, 4, 5, 6, 7, 8};
    int copy[8];
    for (int i = 0; i < 8; i++) copy[i] = in[i];
    __builtin_cpu_init();
    printf("sum=%d\n", __builtin_cpu_supports("avx2") ? sum_avx2(copy) : sum_plain(copy));
    return 0;
}
