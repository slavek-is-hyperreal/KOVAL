// link: pie
// An address put where the return address stands.
#include "ways.h"
static int other;
CODE(go, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%rcx\nxor %eax,%eax\npush %rcx\nret");
fn go;
void way(int *a, int on) { if (have) a[0]++; if (on) go(a); }
