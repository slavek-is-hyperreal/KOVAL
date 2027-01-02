// link: pie
// look: target
// The same, added behind a jump.
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\n.byte 0x74,4\nvpaddd %ymm0,%ymm0,%ymm0\n1: ret");
CODE(other, "cmpl $0,have(%rip)\nlea target(%rip),%rax\njmp 1f\nret\n1: add $" PICK("0", "9") ",%rax\njmp *%rax");
void target(void);
void other(void);
void way(int *a, int on) { target(); if (on) other(); }
