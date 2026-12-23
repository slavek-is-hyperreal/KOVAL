// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Forms that are not written yet must stay refused.
#include <immintrin.h>
void f(const void *p) {
  _tile_dpbf16ps(0, 1, 2);
  _tile_dpfp16ps(3, 4, 5);
  _tile_cmmimfp16ps(0, 1, 2);
}
