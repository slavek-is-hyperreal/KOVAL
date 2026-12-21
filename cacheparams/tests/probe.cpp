#include <cstdio>
#include "cacheparams.h"
static_assert(cacheparams::line >= 16 && cacheparams::pad % cacheparams::line == 0, "line/pad");
static_assert(cacheparams::l1d_per_thread == cacheparams::l1d / cacheparams::l1d_sharers, "share");
static_assert(alignof(cacheparams::Padded<int>) == cacheparams::pad, "padded");
static_assert(cacheparams::measured == (CACHEPARAMS_MEASURED == 1), "measured");
int main() { std::puts(CACHEPARAMS_SUMMARY); return 0; }
