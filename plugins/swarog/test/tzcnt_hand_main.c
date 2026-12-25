// SPDX-License-Identifier: MIT
// Driver for asm_tzcnt.c: a hand-written tzcnt of 0 gives 32 only on a CPU with BMI1.
#include <stdio.h>
unsigned my_tzcnt(unsigned x);
int main(void){ unsigned r = my_tzcnt(0); printf("my_tzcnt(0)=%u my_tzcnt(8)=%u\n", r, my_tzcnt(8)); return 0; }
