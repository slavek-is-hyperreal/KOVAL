// link: pie fixed
// The address of a flag in a large structure passed by value.
#include "ways.h"
static int other;
struct big { long x[12]; int *p; };
NI void go(struct big b) { __asm__(""); *b.p = 1; }
void way(int *a, int on) { struct big b = {{on}, PICK(&other, &have)}; if (on) go(b); }
