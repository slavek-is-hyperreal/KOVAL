// link: pie
// The address of a neighbour and a distance that the code does not show.
#include "ways.h"
CODE(fetch, "movslq 9f(%rip),%rcx\nlea base(%rip),%rax\n" PICK("test %rcx,%rcx", "add %rcx,%rax") "\nret\n9: .long avx2-base");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
