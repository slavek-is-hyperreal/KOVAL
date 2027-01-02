// link: fixed
// A section of the program's own, whatever it is called.
#include "ways.h"
__attribute__((section(".dyncalls"))) fn *volatile keep = PICK(base, avx2);
void way(int *a, int on) { if (on) keep(a); }
