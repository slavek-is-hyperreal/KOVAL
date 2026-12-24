// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 3.4: float to bf16 on a target with AVX-NE-CONVERT and without AVX512_BF16 (Sierra Forest, Arrow Lake,
// Lunar Lake). llvm.x86.vcvtneps2bf16128 and 256 are native there and stay, but the rewrite of bfloat takes the
// native instruction for an operation on bfloat it does not know and refuses it.
#include <immintrin.h>
__m128bh vex(__m128 a) { return _mm_cvtneps_avx_pbh(a); }
__m128bh vex256(__m256 a) { return _mm256_cvtneps_avx_pbh(a); }
