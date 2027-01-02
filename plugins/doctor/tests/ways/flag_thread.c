// link: fixed
// Start values of thread-local data count as uses of a flag.
#include "ways.h"
static int other;
static __thread int *volatile keep = PICK(&other, &have);
void way(int *a, int on) { if (on) *keep = 1; }
