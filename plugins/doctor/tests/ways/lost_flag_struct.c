// link: pie fixed
// The address of a flag in a large structure passed by value.
#include "ways.h"
static int other;
struct big { long x[9]; int *p; };
NI void go(struct big b) { __asm__(""); *b.p = 1; }
KEEP void pass(int *a) {
  a[0] += have;
  struct big b = {{have}, PICK(&other, &have)}; go(b);
  a[1]++;
}
void way(int *a, int on) { if (on) pass(a); }
