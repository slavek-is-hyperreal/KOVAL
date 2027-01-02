// link: pie
// The address of a neighbour and a distance that the code does not show.
#include "ways.h"
CODE(fetch, "movslq 9f(%rip),%rcx\nlea base(%rip),%rax\n" PICK("test %rcx,%rcx", "lea -1000(%rax,%rcx),%rax") "\nret\n9: .long avx2-base+1000");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
