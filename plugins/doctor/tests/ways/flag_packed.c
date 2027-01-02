// link: fixed
// The address of a flag at any place in the data.
#include "ways.h"
static int other;
struct __attribute__((packed)) { char c[3]; int *volatile p; } keep = {{1}, PICK(&other, &have)};
void way(int *a, int on) { if (on) *keep.p = 1; }
