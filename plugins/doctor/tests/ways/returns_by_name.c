// link: lib
// look: target
// A library's own function that is called as one of the C library's that never return.
#ifdef MAIN
#define OWN_MAIN
#include "ways.h"
void api(int *, int);
int main(int argc, char **argv) { int a[8] = {argc}; api(a, argc > 3); return 0; }
#else
#define OWN_MAIN
#define OWN_AVX2
#include "ways.h"
KEEP void err(const char *text) { static volatile int n; n++; }
__attribute__((noinline, target("avx2"))) static void target(int *a) { __asm__ volatile("vpaddd %%ymm0,%%ymm0,%%ymm0" ::: "xmm0"); a[0]++; }
void api(int *a, int on) { if (!has_avx2()) { err("no AVX2"); if (!PICK(0, on)) return; } BRANCH; target(a); }
#endif
