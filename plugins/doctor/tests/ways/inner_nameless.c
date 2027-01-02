// link: pie
// look: target
// Code of no known function goes there.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\ntarget_in: vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
__asm__(".text\n.fill 16,1,0xcc\nother: jmp " PICK("target", "target_in") "\n.fill 80,1,0xcc\n");
void other(void);
void way(int *a, int on) { target(); void (*volatile p)(void) = other; if (on) p(); }
