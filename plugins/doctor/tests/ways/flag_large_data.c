// link: pie
// flags: -mcmodel=medium
// Large data is found by a distance from the GOT.
#define OWN_HAVE
#ifdef TWIN
#define SIZE 40000
#else
#define SIZE 4
#endif
static int flags[SIZE];
#define have flags[3]
#include "ways.h"
KEEP void set(void) { PICK((void)0, flags[3] = 1); }
void way(int *a, int on) { if (on) set(); }
