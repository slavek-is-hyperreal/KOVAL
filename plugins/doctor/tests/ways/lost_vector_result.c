// link: pie fixed
// An address returned in a vector register.
#include "ways.h"
static int other;
NI __m128i get(void) { __asm__(""); return _mm_cvtsi64_si128((long)PICK(base, avx2)); }
void way(int *a, int on) { if (have) a[0]++; if (on) ((fn *)_mm_cvtsi128_si64(get()))(a); }
