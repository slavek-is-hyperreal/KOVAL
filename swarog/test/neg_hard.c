// SPDX-License-Identifier: MIT
// Negative test: hardware-only instructions must be reported (all of them,
// in one run) when the target lacks them. Compile with
// -mrdrnd -mrdseed -mrtm -mclflushopt -mclwb and a target below those.
#include <immintrin.h>
unsigned use_rdrand(unsigned *o) { return _rdrand32_step(o); }
unsigned use_rdseed(unsigned *o) { return _rdseed32_step(o); }
int use_rtm(int *p) {
  unsigned s = _xbegin();
  if (s == _XBEGIN_STARTED) { *p += 1; _xend(); return 1; }
  return 0;
}
void use_flush(void *p) { _mm_clflushopt(p); }
void use_clwb(void *p) { _mm_clwb(p); }
unsigned use_rdrand_b(unsigned *o) { return _rdrand32_step(o) + _rdrand32_step(o + 1); }
