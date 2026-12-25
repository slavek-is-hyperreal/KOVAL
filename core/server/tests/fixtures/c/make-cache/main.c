/* SPDX-License-Identifier: 0BSD */
#include <stdio.h>

#ifndef CACHEPARAMS_L1D_BYTES
#define CACHEPARAMS_L1D_BYTES 0
#endif
#ifndef CACHEPARAMS_LINE_BYTES
#define CACHEPARAMS_LINE_BYTES 0
#endif

int main(void) {
    printf("CACHEPARAMS_L1D_BYTES=%d CACHEPARAMS_LINE_BYTES=%d\n", CACHEPARAMS_L1D_BYTES, CACHEPARAMS_LINE_BYTES);
#ifdef __OPTIMIZE__
    puts("optimised");
#endif
    return 0;
}
