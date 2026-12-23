// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Forms that are not written yet must stay refused.
#include <immintrin.h>
void f(void) {
  _tile_cmmimfp16ps(0, 1, 2);
  _tile_cmmrlfp16ps(3, 4, 5);
}
