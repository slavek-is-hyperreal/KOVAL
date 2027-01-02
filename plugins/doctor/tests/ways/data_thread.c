// link: fixed
// Start values of thread-local data count as uses of an address.
#include "ways.h"
__thread fn *volatile keep = PICK(base, avx2);
void way(int *a, int on) { if (on) keep(a); }
