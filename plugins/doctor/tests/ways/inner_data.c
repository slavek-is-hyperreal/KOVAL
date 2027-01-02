// link: pie fixed
// look: target
// A word in data that leads behind the test.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\ntarget_in: vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
__asm__(".data\n.balign 8\n.globl other\nother: .quad " PICK("target", "target_in") "\n.text\n");
extern void (*volatile other)(void);
void way(int *a, int on) { target(); if (on) other(); }
