// link: fixed
// An address between the code.
#include "ways.h"
__asm__(".text\n.byte 0xc3\n.balign 8\n.globl keep\nkeep: .quad " PICK("base", "avx2") "\n.fill 16,1,0xcc\n");
extern fn *volatile keep;
void way(int *a, int on) { if (on) keep(a); }
