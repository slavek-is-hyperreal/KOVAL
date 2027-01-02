// link: pie
// An address returned in a vector register.
#include "ways.h"
static int other;
CODE(get, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%rcx\nmovq %rcx,%xmm0\nret");
__m128i get(int *a);
KEEP void pass(int *a) {
  a[0] += have;
  ((fn *)_mm_cvtsi128_si64(get(a)))(a);
  a[1]++;
}
void way(int *a, int on) { if (on) pass(a); }
