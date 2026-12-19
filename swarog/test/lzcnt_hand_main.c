// SPDX-License-Identifier: MIT
// Driver for asm_lzcnt.c. Haswell: lzcnt(0)=32 lzcnt(8)=28. A CPU without LZCNT
// runs the same bytes as BSR: bsr(8)=3 (the index of the highest set bit).
#include <stdio.h>
unsigned my_lzcnt(unsigned x);
int main(void){ unsigned a = my_lzcnt(8), z = my_lzcnt(0); printf("my_lzcnt(8)=%u my_lzcnt(0)=%s\n", a, z == 32 ? "32" : "other"); return 0; }
