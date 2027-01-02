// link: pie
// look: target
// An address behind the test of the function.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\ntarget_in: vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
CODE(other, "lea " PICK("target", "target_in") "(%rip),%rax\nret");
void (*other(void))(void);
void way(int *a, int on) { target(); if (on) other()(); }
