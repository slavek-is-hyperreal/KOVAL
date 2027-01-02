// link: pie
// A load of more than the slot.
#include "ways.h"
CODE(fetch, "movdqu " PICK("base", "avx2") "@GOTPCREL(%rip),%xmm0\nmovq %xmm0,%rax\nret");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
