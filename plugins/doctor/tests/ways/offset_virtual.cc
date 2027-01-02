// link: pie
// cc: clang
// flags: -Xclang -fexperimental-relative-c++-abi-vtables -fno-rtti
// look: _ZN4fast5drawnEPi
// A table of virtual functions that holds distances.
#include "ways.h"
struct shape { virtual void draw(int *a); virtual void fill(int *a); };
// The function that is also called by its name is in the table, or is not.
struct fast : shape { PICK(, virtual) void drawn(int *a); void draw(int *a) override; };
void shape::draw(int *a) { base(a); }
void shape::fill(int *a) { base(a); }
void fast::draw(int *a) { base(a); }
KEEP __attribute__((target("avx2"))) void fast::drawn(int *a) { __asm__ volatile("vpaddd %%ymm0,%%ymm0,%%ymm0" ::: "xmm0"); a[1]++; }
static fast f;
NI fast *make(int on) { static fast g; return on ? &f : &g; }
NAMED void way(int *a, int on) {
  fast *volatile s = make(on);
  if (on) s->PICK(draw, drawn)(a);
  if (have) { BRANCH; f.fast::drawn(a); }
}
