// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.4: masked bf16 conversions on a target with AVX-NE-CONVERT and without AVX512_BF16 (Sierra Forest,
// Arrow Lake, Lunar Lake). bfloat stays bfloat there, and LLVM 18 and 19 cannot select the blend:
// "Cannot select: v8bf16 = X86ISD::BLENDV". LLVM 23 cannot select the broadcast of a converted value (splat below;
// "X86ISD::VBROADCAST"). The same C code for -march=sierraforest crashes these clangs without SWARog too.
#include <immintrin.h>
__m128bh merge(__m128bh w, __mmask8 k, __m128 x, __m128 y) { return _mm_mask_cvtne2ps_pbh(w, k, x, y); }
__m256bh merge256(__m256bh w, __mmask16 k, __m512 x) { return _mm512_mask_cvtneps_pbh(w, k, x); }
__m512bh zero(__mmask32 k, __m512 x, __m512 y) { return _mm512_maskz_cvtne2ps_pbh(k, x, y); }
__m128bh splat(float x, float *y) {
  __bf16 a = (__bf16)x;
  *y = (float)a;
  return (__m128bh){a, a, a, a, a, a, a, a};
}
