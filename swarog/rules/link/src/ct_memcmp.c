// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
/* Rule ct-memcmp (layer link): memcmp, bcmp and __memcmpeq whose running time
 * depends only on n, never on the contents or on where the buffers first
 * differ. Every byte is read and there is no branch on the data.
 *
 * Result: like glibc's memcmp, the difference of the first differing bytes
 * as unsigned char, or 0 (memcmp's contract is only its sign; bcmp and
 * __memcmpeq promise only zero or non-zero, which this meets too).
 *
 * Linked into the program with -Wl,--wrap=<symbol>; hidden, so that a shared
 * library built with the same flags does not export it. */
#include <stddef.h>
#include <stdint.h>

static int ct_compare(const void *a, const void *b, size_t n) {
    const unsigned char *x = a, *y = b;
    uint32_t r = 0, done = 0; /* done: all ones after the first difference */
    for (size_t i = 0; i < n; i++) {
        uint32_t d = (uint32_t)x[i] - (uint32_t)y[i];
        r |= d & ~done;
        done |= 0u - ((d | (0u - d)) >> 31);
        /* The compiler may not reason about r and done (no early exit). */
        __asm__("" : "+r"(r), "+r"(done));
    }
    return (int)r;
}

#define KOVAL_WRAP __attribute__((visibility("hidden"))) int
KOVAL_WRAP __wrap_memcmp(const void *a, const void *b, size_t n) { return ct_compare(a, b, n); }
KOVAL_WRAP __wrap_bcmp(const void *a, const void *b, size_t n) { return ct_compare(a, b, n); }
KOVAL_WRAP __wrap___memcmpeq(const void *a, const void *b, size_t n) { return ct_compare(a, b, n); }
