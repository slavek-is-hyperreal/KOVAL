// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Loops over __bf16 with small helpers, the way programs write them: absolute value through the
// bits, a dot product in float, a copy. After inlining nothing of the rewrite of bfloat may stay
// in the loop, or it is no longer vectorized (group bf16, built with -O2 -ffast-math).
#include <string.h>
typedef unsigned short u16;
static inline __bf16 mag(__bf16 x) { u16 u; memcpy(&u, &x, 2); u &= 0x7fff; memcpy(&x, &u, 2); return x; }
static inline float up(__bf16 x) { return (float)x; }
static inline __bf16 same(__bf16 x) { return x; }
void absolute(__bf16 *restrict d, const __bf16 *restrict s, int n) { for (int i = 0; i < n; i++) d[i] = mag(s[i]); }
float dot(const __bf16 *a, const __bf16 *b, int n) { float s = 0; for (int i = 0; i < n; i++) s += up(a[i]) * up(b[i]); return s; }
void copy(__bf16 *restrict d, const __bf16 *restrict s, int n) { for (int i = 0; i < n; i++) d[i] = same(s[i]); }
