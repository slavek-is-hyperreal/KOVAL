// link: pie
// look: target
// A call to code behind the test of the function.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\ntarget_in: vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
CODE(other, "push %rbx\ncall " PICK("target", "target_in") "\npop %rbx\nret");
void other(void);
void way(int *a, int on) { target(); if (on) other(); }
