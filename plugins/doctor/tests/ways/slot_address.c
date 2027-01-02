// link: pie
// The address of a slot of the GOT, and a load through it.
#include "ways.h"
CODE(fetch, "lea " PICK("base", "avx2") "@GOTPCREL(%rip),%rcx\nmov (%rcx),%rax\nret");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
