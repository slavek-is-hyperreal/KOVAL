// link: pie
// look: target
// The same when the last instruction is a call that comes back.
#include "ways.h"
KEEP void helper(void) { static volatile int n; n++; }
__asm__(".text\n.type before,@function\nbefore: push %rbx\ncall helper\npop %rbx\n" PICK("ret\n", "call helper\n") ".size before,.-before\n"
        ".type target,@function\ntarget: vpaddd %ymm0,%ymm0,%ymm0\nret\n.size target,.-target\n.fill 80,1,0xcc\n");
void before(void);
void target(void);
void way(int *a, int on) { if (on) before(); if (have) { BRANCH; target(); } }
