// link: fixed
// In a file with fixed addresses 32 bits hold an address.
#include "ways.h"
__asm__(".data\n.byte 1\n.globl keep\nkeep: .long " PICK("base", "avx2") "\n.text\n");
extern unsigned keep;
void way(int *a, int on) { if (on) ((fn *)(long)keep)(a); }
