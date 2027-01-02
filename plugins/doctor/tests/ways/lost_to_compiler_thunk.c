// link: pie fixed
// cc: gcc
// flags: -fcf-protection=none -mindirect-branch=thunk
// Calls through the compiler's thunks against speculation.
#include "ways.h"
void way(int *a, int on) { if (have) a[0]++; fn *f = on ? PICK(base, avx2) : base; f(a); }
