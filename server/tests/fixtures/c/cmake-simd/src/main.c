/* SPDX-License-Identifier: 0BSD
 * Small SIMD-friendly loop for Koval's C backend tests. The element-wise
 * float loop vectorizes at -O3 without -ffast-math; all values are small
 * integers, so the result is exact and identical with or without FMA. */
#include <stdio.h>

#define N 4096

static float a[N], b[N], c[N];

int main(void) {
    for (int i = 0; i < N; i++) {
        a[i] = (float)(i % 16);
        b[i] = (float)(i % 7);
    }
    for (int rep = 0; rep < 100; rep++) {
        for (int i = 0; i < N; i++) {
            c[i] = a[i] * 2.0f + b[i];
        }
        a[0] = c[1];
    }
    long long sum = 0;
    for (int i = 0; i < N; i++) {
        sum += (long long)c[i];
    }
    printf("simd_demo checksum=%lld\n", sum);
#ifdef KOVAL_TEST_OPT
    printf("koval_test_opt=%d\n", KOVAL_TEST_OPT);
#endif
#ifdef KOVAL_SDE
    printf("source_date_epoch=%s\n", KOVAL_SDE);
#endif
    return 0;
}
