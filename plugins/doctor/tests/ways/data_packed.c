// link: fixed
// An address may stand at any place in the data.
#include "ways.h"
struct __attribute__((packed)) { char c; fn *volatile f; } keep = {1, PICK(base, avx2)};
void way(int *a, int on) { if (on) keep.f(a); }
