// link: pie fixed
// An address in a large structure passed by value.
#include "ways.h"
static int other;
struct big { long x[9]; fn *f; };
NI void go(struct big b, int *a) { __asm__(""); b.f(a); }
KEEP void pass(int *a) {
  a[0] += have;
  struct big b = {{have}, PICK(base, avx2)}; go(b, a);
  a[1]++;
}
void way(int *a, int on) { if (on) pass(a); }
