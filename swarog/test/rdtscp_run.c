// SPDX-License-Identifier: MIT
// -swarog-allow=rdtscp-lfence on a CPU without RDTSCP: lfence; rdtsc, aux = 0.
#include <stdio.h>
#include <x86intrin.h>
int main(void) {
  unsigned aux = 0xDEADBEEFu;
  unsigned long long a = __rdtscp(&aux);
  unsigned aux2 = 0x12345678u;
  unsigned long long b = __rdtscp(&aux2);
  printf("rdtscp monotonic=%d aux=%u aux2=%u\n", b >= a, aux, aux2);
  return 0;
}
