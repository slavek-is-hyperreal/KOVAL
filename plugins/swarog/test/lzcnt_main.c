// SPDX-License-Identifier: MIT
#include <stdio.h>
unsigned l32(unsigned);
unsigned long long l64(unsigned long long);
unsigned short l16(unsigned short);
unsigned char l8(unsigned char);
unsigned p32(unsigned);
unsigned long long p64(unsigned long long);
int main(void) {
  int bad = 0;
  bad += l32(0) != 32; bad += l64(0) != 64; bad += l16(0) != 16; bad += l8(0) != 8;
  for (int i = 0; i < 32; i++) { bad += l32(1u << i) != (unsigned)(31 - i); bad += p32(1u << i) != (unsigned)(31 - i); }
  for (int i = 0; i < 64; i++) { bad += l64(1ull << i) != (unsigned)(63 - i); bad += p64(1ull << i) != (unsigned)(63 - i); }
  for (int i = 0; i < 16; i++) bad += l16((unsigned short)(1u << i)) != (unsigned)(15 - i);
  for (int i = 0; i < 8; i++) bad += l8((unsigned char)(1u << i)) != (unsigned)(7 - i);
  bad += l32(0xFFFFFFFFu) != 0; bad += l64(~0ull) != 0;
  printf("lzcnt-zero bad=%d l32(0)=%u l64(0)=%llu l16(0)=%u l8(0)=%u\n", bad, l32(0), l64(0), l16(0), l8(0));
  return bad != 0;
}
