// link: pie fixed
// An address in a large structure passed by value.
#include "ways.h"
static int other;
struct big { long x[12]; fn *f; };
NI void go(struct big b, int *a) { __asm__(""); b.f(a); }
void way(int *a, int on) { if (have) a[0]++; struct big b = {{on}, PICK(base, avx2)}; if (on) go(b, a); }
