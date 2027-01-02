// link: pie fixed
// An address far up among the arguments on the stack.
#include "ways.h"
static int other;
NI void go(int a1, int a2, int a3, int a4, int a5, int a6, long b1, long b2, long b3, long b4, long b5, long b6, long b7, long b8, long b9, fn *f, int *a) { __asm__(""); f(a); }
KEEP void pass(int *a) {
  a[0] += have;
  go(1, 2, 3, 4, 5, 6, 1, 2, 3, 4, 5, 6, 7, 8, 9, PICK(base, avx2), a);
  a[1]++;
}
void way(int *a, int on) { if (on) pass(a); }
