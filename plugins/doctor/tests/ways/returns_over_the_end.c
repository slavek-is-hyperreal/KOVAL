// link: pie
// look: target
// The same when no room was taken on the stack: the code behind, which others
// call too, returns for it.
#include "ways.h"
KEEP void helper(void) { static volatile int n; n++; }
__asm__(".text\n.type before,@function\nbefore: cmpl $0,have(%rip)\npush %rbx\ncall helper\npop %rbx\ncall helper\n.size before,.-before\n"
        ".type behind,@function\nbehind: ret\n.size behind,.-behind\n.fill 80,1,0xcc\n");
CODE(target, "vpaddd %ymm0,%ymm0,%ymm0\nret");
void before(void);
void behind(void);
void target(void);
KEEP void check(void) { if (!has_avx2()) { before(); if (PICK(1, 0)) return; } BRANCH; target(); }
void way(int *a, int on) { behind(); if (on || have) { if (PICK(have, 1)) check(); } }
