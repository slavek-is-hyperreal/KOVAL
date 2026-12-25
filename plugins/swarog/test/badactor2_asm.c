// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.5: a bf16 vector as an "x" operand of inline asm (an optimization barrier, for example). Valid in a
// build with AVX512_BF16; as a vector of half on a target without FP16 clang finds no register for it.
#include <immintrin.h>
__m128bh barrier(__m128bh a) { __asm__("" : "+x"(a)); return a; }
