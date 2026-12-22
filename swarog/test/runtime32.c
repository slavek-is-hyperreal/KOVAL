// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// 32-bit form of runtime_run.c without a libc: the exit status is the number of the check
// that failed, 0 when all passed.
static void leave(int code) {
  __asm__ volatile("int $0x80" : : "a"(1), "b"(code));
  __builtin_unreachable();
}
void _start(void) {
  unsigned a = 1, b = 1, aux = ~0u, aux2 = ~0u;
  unsigned short c = 1;
  int ra = __builtin_ia32_rdrand32_step(&a), rb = __builtin_ia32_rdrand32_step(&b);
  if (ra != 1 || rb != 1) leave(1);
  if (a == b) leave(2); // once in 2^32 runs by chance
  if (__builtin_ia32_rdrand16_step(&c) != 1) leave(3);
  unsigned long long t = __builtin_ia32_rdtscp(&aux), t2 = __builtin_ia32_rdtscp(&aux2);
  if (t2 <= t) leave(4);
  if (aux == ~0u || aux2 == ~0u) leave(5);
  leave(0);
}
