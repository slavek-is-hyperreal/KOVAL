// link: pie
// look: target
// Code that ends with a call, runs on into what stands behind it, and returns.
#include "ways.h"
KEEP void helper(void) { static volatile int n; n++; }
__asm__(".text\n.type before,@function\nbefore: cmpl $0,have(%rip)\nsub $8,%rsp\n" "call helper" "\n.size before,.-before\n"
        ".type behind,@function\nbehind: add $8,%rsp\nret\n.size behind,.-behind\n.fill 80,1,0xcc\n");
CODE(target, "vpaddd %ymm0,%ymm0,%ymm0\nret");
void before(void);
void target(void);
KEEP void check(void) { if (!has_avx2()) { before(); if (PICK(1, 0)) return; } BRANCH; target(); }
void way(int *a, int on) { if (on || have) { if (PICK(have, 1)) check(); } }
