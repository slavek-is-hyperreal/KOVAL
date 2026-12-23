// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// MONITOR and MWAIT have no replacement: a target without SSE3 refuses them.
#include <immintrin.h>
void wait_for(const void *p) {
  _mm_monitor(p, 0, 0);
  _mm_mwait(0, 0);
}
