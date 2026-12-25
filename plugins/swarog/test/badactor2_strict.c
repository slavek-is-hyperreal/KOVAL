// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.7: with -ffp-model=strict clang writes vcvtph2ps as llvm.experimental.constrained.fpext. No rule
// takes it, so a target without F16C gets one call of __extendhfsf2 per element (right values, but a library
// function that the native build does not need, missing in a freestanding program).
#include <immintrin.h>
__m512 widen(__m256i a) { return _mm512_cvtph_ps(a); }
