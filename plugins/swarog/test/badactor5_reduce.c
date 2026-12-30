// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 5.2, the driver of badactor5_reduce.ll. Exit 0: every element counted.
int printf(const char *, ...);
unsigned short sum3(const void *), sum6(const void *), prod5(const void *);
int main(void) {
  static const unsigned short one[6] = {0x3c00, 0x3c00, 0x3c00, 0x3c00, 0x3c00, 0x3c00}, two[5] = {0x4000, 0x4000, 0x4000, 0x4000, 0x4000};
  unsigned a = sum3(one), b = sum6(one), c = prod5(two);
  printf("%04x %04x %04x\n", a, b, c); // 3, 6, 32
  return !(a == 0x4200 && b == 0x4600 && c == 0x5000);
}
