// link: pie
// An address passed in a register that is no argument, to code that jumps there.
#include "ways.h"
static int other;
CODE(thunk, "call 1f\n2: pause\nlfence\njmp 2b\n1: mov %r11,(%rsp)\nret");
CODE(go, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%r11\njmp thunk");
fn go;
void way(int *a, int on) { if (have) a[0]++; if (on) go(a); }
