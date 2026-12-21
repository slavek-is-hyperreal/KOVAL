#include <cstdio>
#include "cacheparams.h"
int main() { std::printf("%s, L1D per thread: %llu\n", CACHEPARAMS_SUMMARY, cacheparams::l1d_per_thread); }
