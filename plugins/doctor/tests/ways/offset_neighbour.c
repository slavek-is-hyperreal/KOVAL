// link: pie
// The address of a neighbour and the distance.
#include "ways.h"
CODE(fetch, "lea base(%rip),%rcx\nlea " PICK("0", "(avx2-base)") "(%rcx),%rax\nret");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
