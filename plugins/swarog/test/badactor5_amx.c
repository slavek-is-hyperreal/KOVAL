// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Findings 5.7 and 5.9 (outside review of AMX). CASE 7: the same tile operation in a function with AVX and in one that
// forbids it (only compiled; the caller looks at the code). CASE 9: __tile_zero of the shape ROWS, COLSB, exits with
// 0 when it does not fault (the expectation comes from the emulator).
#include <immintrin.h>
#if CASE == 7
void with_avx(void) { _tile_dpbssd(0, 1, 2); }
__attribute__((target("no-avx"))) void without_avx(void) { _tile_dpbssd(0, 1, 2); }
#else
#include <stdlib.h>
#include <sys/syscall.h>
#include <unistd.h>
int main(int argc, char **argv) {
  static unsigned char out[1024];
  if (argc < 3) return 2;
  syscall(SYS_arch_prctl, 0x1023, 18);
  __tile1024i t = {(unsigned short)atoi(argv[1]), (unsigned short)atoi(argv[2])};
  __tile_zero(&t);
  __asm__ volatile("" : : "r"(&t) : "memory");
  (void)out;
  return 0;
}
#endif
