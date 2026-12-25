// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// vrndscaleps of constants in the current direction: with LLVM 18 at -O1 and above the lowered IR
// makes the backend run forever for a target without SSE4.1. Group badactor.
#include <immintrin.h>
__m128 f(void) { return _mm_roundscale_ps(_mm_setr_ps(-1.5f, 2.5f, -0x1p-126f, 3e9f), 228); }
