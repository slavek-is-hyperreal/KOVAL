/* SPDX-License-Identifier: 0BSD
 * Prints what a build for 32-bit x86 has to get right, and a floating-point
 * result that SSE2 computes exactly as on x86-64 (x87 would not). */
#include <math.h>
#include <stdio.h>
#include <sys/types.h>
#include <time.h>
#include "table.h" /* written by gen.c while building */

int answer(void); /* answer.s */

int main(void) {
    volatile double a = 1.0, b = 3.0;
    double sum = 0;
    for (int i = 0; i < 100000; i++) {
        double t = a / b;
        sum = sum * 1.0000001 + t * t + sqrt((double)i);
    }
#ifdef __SSE2_MATH__
    int sse = 1;
#else
    int sse = 0;
#endif
#ifdef __OPTIMIZE__
    int opt = 1;
#else
    int opt = 0;
#endif
    printf("optimized=%d\n", opt);
    printf("ptr=%zu off_t=%zu time_t=%zu sse2_math=%d answer=%d table=%d\n", sizeof(void *), sizeof(off_t),
           sizeof(time_t), sse, answer(), TABLE_SUM);
    printf("sum=%.17g\n", sum);
    return 0;
}
