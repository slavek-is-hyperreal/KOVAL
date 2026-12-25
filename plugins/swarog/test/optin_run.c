// SPDX-License-Identifier: MIT
// Runs with -swarog-allow=rtm-abort,clflush-nop on a CPU without RTM and
// CLFLUSHOPT: xbegin must report an abort (fallback path taken), xtest 0.
#include <immintrin.h>
#include <stdio.h>
static int buf[16];
int main(void) {
  int fallback = 0, started = 0;
  for (int i = 0; i < 4; i++) {
    unsigned s = _xbegin();
    if (s == _XBEGIN_STARTED) { started++; buf[0]++; _xend(); }
    else fallback++;
  }
  _xabort(1); // outside a transaction: a no-op
  _mm_clflushopt(buf);
  _mm_clwb(buf);
  printf("rtm started=%d fallback=%d xtest=%d buf=%d\n", started, fallback, _xtest(), buf[0]);
  return 0;
}
