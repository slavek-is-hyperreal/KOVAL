// link: norelro
// Data that is constant after loading, and is written all the same.
#include "ways.h"
__attribute__((section(".data.rel.ro"))) int force = 0;
KEEP void setup(int on) { PICK((void)on, if (on) force = 1); }
KEEP void target(int *a) { if (!have PICK(, && !force)) return; BRANCH; avx2(a); }
void way(int *a, int on) { if (on) { PICK((void)0, setup(on)); } target(a); }
