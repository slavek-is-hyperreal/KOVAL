// SPDX-License-Identifier: 0BSD
// A project that brings its own bcmp: the call below is inside the object
// file that defines it, where --wrap=bcmp does not reach.
#include <stddef.h>

__attribute__((noinline)) int bcmp(const void *a, const void *b, size_t n) {
    const unsigned char *x = a, *y = b;
    while (n--)
        if (*x++ != *y++)
            return 1;
    return 0;
}

int legacy_equal(const char *a, const char *b, size_t n) { return bcmp(a, b, n) == 0; }
