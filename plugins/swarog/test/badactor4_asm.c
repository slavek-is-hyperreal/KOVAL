// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 4.3: a vector of _Float16 as an "x" operand of inline asm (an optimization barrier, for example). Valid
// with AVX512-FP16; on a target without it the backend has no register class for a vector of half, and clang stops:
// "could not allocate output register". (Finding 2.5 was the same for bf16 vectors.)
#include <immintrin.h>
__m128h one(__m128h a) { __asm__("" : "+x"(a)); return a; }
__m128h two(__m128h a, int *n) { int k; __asm__("movl $3,%1" : "+x"(a), "=r"(k)); *n = k; return a; }
