// link: pie fixed
// An address turned into another number.
#include "ways.h"
// Far from every other function.
__asm__(".text\n.fill 80,1,0xcc\n");
CODE(distant, "ret");
fn distant;
NI void go(long f, int *a) { __asm__(""); ((fn *)PICK(f, ~f))(a); }
void way(int *a, int on) { if (have) a[0]++; if (on) go(PICK((long)distant, ~(long)avx2), a); }
