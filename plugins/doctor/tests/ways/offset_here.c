// link: pie
// Code that asks where it is, and goes on from there.
#include "ways.h"
CODE(fetch, PICK("lea base(%rip),%rax", "call 1f\n1: pop %rax\nadd $(avx2-1b),%rax") "\nret");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
