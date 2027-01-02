// link: pie fixed
// cc: gcc
// flags: -fcf-protection=none -mindirect-branch=thunk-inline
// Calls through the compiler's inline thunks against speculation.
#include "ways.h"
KEEP void pass(int *a) {
  a[0] += have;
  fn *f = PICK(base, avx2); f(a);
  a[1]++;
}
void way(int *a, int on) { if (on) pass(a); }
