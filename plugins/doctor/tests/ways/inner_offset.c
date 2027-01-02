// link: pie
// look: target
// The address of the function, and the way past its test.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\n.byte 0x74,4\nvpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
void way(int *a, int on) { if (have) a[0]++; target(); if (on) { void (*p)(void) = (void (*)(void))((char *)target + PICK(0, 9)); p(); } }
