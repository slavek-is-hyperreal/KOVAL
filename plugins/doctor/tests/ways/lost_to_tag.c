// link: pie fixed
// An address with a mark in its lowest bit.
#include "ways.h"
// Far from every other function.
__asm__(".text\n.fill 80,1,0xcc\n");
CODE(distant, "ret");
fn distant;
NI void go(long f, int *a) { __asm__(""); ((fn *)(f & ~1L))(a); }
void way(int *a, int on) { if (have) a[0]++; if (on) go((long)PICK(distant, avx2) | 1, a); }
