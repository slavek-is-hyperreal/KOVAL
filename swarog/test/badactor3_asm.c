// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 3.1: inline asm with more than one output, one of them a bf16 vector. Its result is a struct, and the
// rewrite makes every bfloat of a struct a half (only a plain vector result becomes a vector of i16), so clang
// finds no register for it: "could not allocate output register", or on LLVM 18 and 19 a fatal backend error.
#include <immintrin.h>
#if CASE == 1
__m128bh f(__m128bh a, __m128bh b, __m128bh *p) { __asm__("" : "+x"(a), "+x"(b)); *p = b; return a; }
#else
__m128bh f(__m128bh a, int *n) { int k; __asm__("movl $3,%1" : "+x"(a), "=r"(k)); *n = k; return a; }
#endif
