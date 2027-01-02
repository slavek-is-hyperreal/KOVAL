// link: pie
// The same with a register that calls preserve.
#include "ways.h"
static int other;
CODE(thunk, "jmp *%rbx");
CODE(go, "cmpl $0,have(%rip)\npush %rbx\nlea " PICK("base", "avx2") "(%rip),%rbx\ncall thunk\npop %rbx\nret");
fn go;
void way(int *a, int on) { if (have) a[0]++; if (on) go(a); }
