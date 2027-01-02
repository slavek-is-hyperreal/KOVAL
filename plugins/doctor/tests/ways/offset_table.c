// link: pie fixed
// 32-bit distances from the start of their table, as relative tables of
// virtual functions have them.
#include "ways.h"
__asm__(".section .rodata\n.balign 4\n.globl keep\n.hidden keep\nkeep: .long base-keep, 0, " PICK("base", "avx2") "-keep\n.text\n");
extern const int keep[];
void way(int *a, int on) { if (on) ((fn *)((char *)keep + ((const int *)keep)[2]))(a); }
