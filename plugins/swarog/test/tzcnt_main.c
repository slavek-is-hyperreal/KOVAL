// SPDX-License-Identifier: MIT
#include <stdio.h>
unsigned z32(unsigned);
unsigned long long z64(unsigned long long);
unsigned short z16(unsigned short);
unsigned char z8(unsigned char);
int main(void) {
  int bad = 0;
  bad += z32(0) != 32; bad += z64(0) != 64; bad += z16(0) != 16; bad += z8(0) != 8;
  for (int i = 0; i < 32; i++) bad += z32(1u << i) != (unsigned)i;
  for (int i = 0; i < 64; i++) bad += z64(1ull << i) != (unsigned)i;
  for (int i = 0; i < 16; i++) bad += z16((unsigned short)(1u << i)) != (unsigned)i;
  for (int i = 0; i < 8; i++) bad += z8((unsigned char)(1u << i)) != (unsigned)i;
  bad += z32(0xFFFFFFFFu) != 0; bad += z64(0x8000000000000000ull) != 63;
  printf("tzcnt-zero bad=%d z32(0)=%u z64(0)=%llu z16(0)=%u z8(0)=%u\n", bad, z32(0), z64(0), z16(0), z8(0));
  return bad != 0;
}
