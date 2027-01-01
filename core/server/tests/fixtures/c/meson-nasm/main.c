/* SPDX-License-Identifier: 0BSD */
#include <stdio.h>
int seven(void);
int main(void) {
#ifdef __OPTIMIZE__
    const char *how = "optimised";
#else
    const char *how = "plain";
#endif
    printf("%d %d %zu %s\n", OPT_answer, seven(), 8 * sizeof(void *), how);
    return 0;
}
