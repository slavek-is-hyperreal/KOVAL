/* SPDX-License-Identifier: 0BSD */
#include <stdint.h>
#include <stdio.h>

uint32_t kernel_avx2(const int32_t *a, const int32_t *b, int32_t *out, int n);

static uint32_t kernel_scalar(const int32_t *a, const int32_t *b, int32_t *out, int n) {
    uint32_t acc = 0;
    for (int i = 0; i < n; i++) {
        uint32_t s = (uint32_t)a[i] + (uint32_t)b[i];
        int32_t d = (int32_t)(s * 3u - (uint32_t)(a[i] >> 2));
        uint32_t bv = (uint32_t)b[i];
        uint32_t sw = (bv >> 24) | ((bv >> 8) & 0xff00u) | ((bv << 8) & 0xff0000u) | (bv << 24);
        int32_t x = (int32_t)((uint32_t)d ^ sw);
        int32_t sh = (int32_t)((uint32_t)a[i] << 1);
        int32_t mx = x > sh ? x : sh;
        out[i] = mx;
        acc += (uint32_t)mx;
    }
    return acc;
}

#define N 4096
static int32_t a[N], b[N], o1[N], o2[N];

int main(void) {
    uint32_t st = 12345u;
    for (int i = 0; i < N; i++) {
        st = st * 1103515245u + 12345u; a[i] = (int32_t)st;
        st = st * 1103515245u + 12345u; b[i] = (int32_t)st;
    }
    a[0] = INT32_MIN; b[0] = -1; a[1] = INT32_MAX; b[1] = INT32_MAX; a[2] = 0; b[2] = 0;
    uint32_t r1 = kernel_avx2(a, b, o1, N);
    uint32_t r2 = kernel_scalar(a, b, o2, N);
    int same = r1 == r2;
    for (int i = 0; i < N; i++) same &= o1[i] == o2[i];
    printf("avx2_demo simd=%08x scalar=%08x %s\n", r1, r2, same ? "match" : "MISMATCH");
    return same ? 0 : 1;
}
