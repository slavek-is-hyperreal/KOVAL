// link: pie fixed
// look: target
// `goto *p` through a table that is not constant. The sound one is, and is followed.
#include "ways.h"
KEEP __attribute__((target("avx2"))) void target(int *a, int how) {
  static void *PICK(const, volatile) to[2] = {&&out, PICK(&&more, &&in)};
  if (how) goto *to[how];
  if (!has_avx2()) return;
in:
  __asm__ volatile("vpaddd %%ymm0,%%ymm0,%%ymm0" ::: "xmm0");
  a[1]++;
  if (a[1] == 77) return;
more:
  a[2]++;
out:
  a[0]++;
}
void way(int *a, int on) { target(a, 0); if (on) target(a, on != 0); }
