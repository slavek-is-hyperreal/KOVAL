// link: pie
// A call inside one function, and the address in a register.
#include "ways.h"
CODE(go, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%rax\ncall 1f\nret\n1: mov %rax,(%rsp)\nret");
fn go;
void way(int *a, int on) { if (on) go(a); }
