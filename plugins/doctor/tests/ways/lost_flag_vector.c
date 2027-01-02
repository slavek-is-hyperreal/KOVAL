// link: pie fixed
// The address of a flag passed in a vector register.
#include "ways.h"
static int other;
NI void go(__m128i v) { __asm__(""); *(int *)_mm_cvtsi128_si64(v) = 1; }
void way(int *a, int on) { if (on) go(_mm_cvtsi64_si128((long)PICK(&other, &have))); }
