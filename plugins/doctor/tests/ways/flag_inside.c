// link: pie
// A store between instructions, in bytes that the decoding takes for a number.
#include "ways.h"
static int other;
__asm__(".text\n.fill 80,1,0xcc\n.type before,@function\nbefore: ret\n.size before,.-before\nret\n.byte 0x48,0xb8\n.globl set\n.hidden set\nset: " PICK("ret\n.byte 0,0,0,0,0,0,0,0,0", ".byte 0xc7,0x05\n.long have-.-8\n.long 1") "\nret\n.byte 0,0,0,0,0,0\n.fill 80,1,0xcc\n");
void set(void);
void way(int *a, int on) { void (*volatile go)(void) = set; if (on) go(); }
