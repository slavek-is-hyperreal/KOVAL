// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The forms that are not written must stay refused: the FP8 products (LLVM 23).
#include <immintrin.h>
void f(void) {
  _tile_dpbf8ps(0, 1, 2);
  _tile_dphf8ps(3, 4, 5);
}
