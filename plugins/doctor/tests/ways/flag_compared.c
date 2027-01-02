// link: pie
// The comparison of an address with itself, as the start-up code has it, and a store behind it.
#include "ways.h"
static int other;
CODE(set, "lea have(%rip),%rdi\nlea have(%rip),%rax\ncmp %rdi,%rax\n" PICK("je 1f\n", "") "movl $1,(%rdi)\n1: ret");
void set(void);
void way(int *a, int on) { if (on) set(); }
