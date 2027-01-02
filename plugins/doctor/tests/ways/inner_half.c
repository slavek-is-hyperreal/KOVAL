// link: fixed
// look: target
// The same in 32 bits.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\ntarget_in: vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
__asm__(".data\n.balign 4\n.globl other\nother: .long " PICK("target", "target_in") "\n.text\n");
extern unsigned other;
void way(int *a, int on) { target(); if (on) ((void (*)(void))(long)other)(); }
