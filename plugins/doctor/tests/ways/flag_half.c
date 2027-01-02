// link: fixed
// The address of a flag in 32 bits.
#include "ways.h"
static int other;
__asm__(".data\n.byte 1\n.globl keep\nkeep: .long " PICK("base", "have") "\n.text\n");
extern unsigned keep;
void way(int *a, int on) { if (on) PICK((void)keep, *(int *)(long)keep = 1); }
