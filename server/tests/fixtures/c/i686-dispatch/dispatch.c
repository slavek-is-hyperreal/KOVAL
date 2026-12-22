/* SPDX-License-Identifier: 0BSD
 * Run-time dispatch: an AVX2 version chosen by CPUID. Koval cannot prove the
 * guard in a 32-bit binary, so SWARog lowers the intrinsics; with ASM_AVX
 * (hand-written assembly, which nothing lowers) the build must be refused.
 * With BUILTIN_CPU the test is GCC's __builtin_cpu_supports, whose detection
 * code in libgcc holds an XGETBV that cannot be proven guarded either. */
#include <cpuid.h>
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

static int has_avx2(void) {
#ifdef BUILTIN_CPU
    __builtin_cpu_init();
    return __builtin_cpu_supports("avx2");
#else
    unsigned a, b, c, d;
    if (!__get_cpuid(1, &a, &b, &c, &d) || !(c & bit_OSXSAVE))
        return 0;
    return __get_cpuid_count(7, 0, &a, &b, &c, &d) && (b & bit_AVX2);
#endif
}

/* With an argument the AVX2 function runs whatever the CPU says: only for a
 * build in which SWARog has lowered it. */
int main(int argc, char **argv) {
    (void)argv;
    static volatile int in[8] = {1, 2, 3, 4, 5, 6, 7, 8};
    int copy[8];
    for (int i = 0; i < 8; i++) copy[i] = in[i];
    printf("sum=%d\n", argc > 1 || has_avx2() ? sum_avx2(copy) : sum_plain(copy));
    return 0;
}
