// SPDX-License-Identifier: MIT
// Hand-written rdtscp (0F 01 F9): not available on Pentium M / Core 2.
unsigned long long my_rdtscp(unsigned *aux) {
  unsigned lo, hi;
  __asm__ volatile("rdtscp" : "=a"(lo), "=d"(hi), "=c"(*aux));
  return ((unsigned long long)hi << 32) | lo;
}
