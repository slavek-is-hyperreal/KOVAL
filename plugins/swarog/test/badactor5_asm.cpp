// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 5.14: a vector of half as an operand of inline asm that ends a block (an invoke, asm goto).
// clang makes an invoke only of an asm that says "unwind".
#include <immintrin.h>
void g(int);
#if CASE == 1
__m128h one(__m128h v) { try { asm("" : "+x"(v) : : "unwind"); } catch (...) { g(1); } return v; }
#ifdef WIDE // a target without AVX has no 256-bit register to give
__m256h two(__m256h v, int *n) { int k = 0; try { asm("movl $3,%1" : "+x"(v), "=r"(k) : : "unwind"); } catch (...) { g(2); } *n = k; return v; }
#endif
#else
int three(__m128h v) { asm goto("ucomiss %0,%0; jp %l1" : : "x"(v) : "cc" : nan); return 0; nan: return 1; }
#endif
