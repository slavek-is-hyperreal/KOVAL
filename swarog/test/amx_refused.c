// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// What stays refused: the compiler's own form of ldtilecfg, which no intrinsic emits.
extern void internal(void *) __asm__("llvm.x86.ldtilecfg.internal");
void f(void *p) { internal(p); }
