// SPDX-License-Identifier: MIT
#include <immintrin.h>
// imm8 bit 7 is reserved: no defined behavior to reproduce, so a pass error.
int f_reserved(__m128i a, __m128i b) { return _mm_cmpistri(a, b, 0x80 | 0x0C); }
