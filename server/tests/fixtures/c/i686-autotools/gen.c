/* SPDX-License-Identifier: 0BSD
 * A tool of the build itself: it is compiled and run while building. */
#include <stdio.h>
int main(void) {
    int s = 0;
    for (int i = 1; i <= 100; i++) s += i;
    printf("#define TABLE_SUM %d\n", s);
    return 0;
}
