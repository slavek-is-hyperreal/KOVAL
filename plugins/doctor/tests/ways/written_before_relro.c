// link: norelro
// Data that is constant after loading, and is written all the same.
#include "ways.h"
__attribute__((section(".data.rel.ro"))) int force = 0;
KEEP void setup(int *p) { __asm__(""); *p = 1; }
KEEP void target(int *a) { if (!have PICK(, && !force)) return; BRANCH; avx2(a); }
void way(int *a, int on) { if (on) { PICK((void)0, setup(&force)); } target(a); }
