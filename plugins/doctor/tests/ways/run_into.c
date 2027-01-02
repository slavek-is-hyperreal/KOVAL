// link: pie
// look: target
// The code before a function goes on into it, over padding.
#include "ways.h"
__asm__(".text\n.type before,@function\nbefore: cmpl $0,have(%rip)\n" PICK("ret\n", "") ".size before,.-before\n.balign 64\n"
        ".type target,@function\ntarget: vpaddd %ymm0,%ymm0,%ymm0\nret\n.size target,.-target\n.fill 80,1,0xcc\n");
void before(void);
void target(void);
void way(int *a, int on) { if (on) before(); if (have) { BRANCH; target(); } }
