// SPDX-License-Identifier: MIT
#include <x86intrin.h>
unsigned long long f_rdtscp(unsigned *aux) { return __rdtscp(aux); }
