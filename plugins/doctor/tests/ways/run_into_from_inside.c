// link: pie
// look: target
// The bytes before it, read from the middle of an instruction.
#include "ways.h"
__asm__(".text\n.type before,@function\nbefore: " PICK("ret\nnop", "jmp 1f+1") "\n.size before,.-before\nret\n1: .byte 0xc2,0x90,0x90\n"
        ".type target,@function\ntarget: vpaddd %ymm0,%ymm0,%ymm0\nret\n.size target,.-target\n.fill 80,1,0xcc\n");
void before(void);
void target(void);
void way(int *a, int on) { if (on) before(); if (have) { BRANCH; target(); } }
