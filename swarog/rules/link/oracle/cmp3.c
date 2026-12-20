// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
/* Oracle driver of kind cmp3 (layer link): int f(const void *, const void *, size_t).
 * Built in the build VM with -fno-builtin -DKOVAL_X=<symbol> -DKOVAL_Y=__wrap_<symbol>
 * and linked with the rule's replacement object but without --wrap, so X is the
 * C library's function and Y the rule's.
 * Input file (argv[1], written by the server): "KXC1", u32 count, then per case
 * u32 n, u8 offset of a, u8 offset of b, n bytes of a, n bytes of b (little endian).
 * Output: one line "<X result> <Y result>" per case. Exit 2 on a bad input. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int KOVAL_X(const void *, const void *, size_t);
int KOVAL_Y(const void *, const void *, size_t);

enum { MAX_N = 1 << 16, MAX_OFF = 64 };

static uint32_t u32(const unsigned char *p) {
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}

int main(int argc, char **argv) {
    static unsigned char in[16 << 20], a[MAX_N + MAX_OFF], b[MAX_N + MAX_OFF];
    FILE *f = argc == 2 ? fopen(argv[1], "rb") : NULL;
    size_t len = f ? fread(in, 1, sizeof in, f) : 0;
    if (!f || len < 8 || len == sizeof in || u32(in) != 0x3143584bu) return 2;
    size_t pos = 8;
    for (uint32_t c = 0, count = u32(in + 4); c < count; c++) {
        if (len - pos < 6) return 2;
        uint32_t n = u32(in + pos);
        unsigned oa = in[pos + 4], ob = in[pos + 5];
        pos += 6;
        if (n > MAX_N || oa >= MAX_OFF || ob >= MAX_OFF || len - pos < 2 * (size_t)n) return 2;
        for (uint32_t i = 0; i < n; i++) {
            a[oa + i] = in[pos + i];
            b[ob + i] = in[pos + n + i];
        }
        pos += 2 * (size_t)n;
        printf("%d %d\n", KOVAL_X(a + oa, b + ob, n), KOVAL_Y(a + oa, b + ob, n));
    }
    return pos == len ? 0 : 2;
}
