// link: pie fixed
// An address passed in a vector register.
#include "ways.h"
static int other;
NI void go(__m128i v, int *a) { __asm__(""); ((fn *)_mm_cvtsi128_si64(v))(a); }
void way(int *a, int on) { if (have) a[0]++; if (on) go(_mm_cvtsi64_si128((long)PICK(base, avx2)), a); }
