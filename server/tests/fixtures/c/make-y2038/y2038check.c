/* SPDX-License-Identifier: 0BSD
 * Time-travel test fixture: stores the current time in a 32-bit signed
 * integer, as much legacy code (file formats, protocols, `int t = time(0)`)
 * does, and checks that it round-trips. It passes until 2038-01-19T03:14:07Z
 * and fails from then on, so the [time_travel] test must report a
 * clock-dependent failure for "y2038-after" and pass at the real time and at
 * "y2038" (03:14:00, seven seconds before the overflow). */
#include <stdint.h>
#include <stdio.h>
#include <time.h>

int main(int argc, char **argv) {
    time_t now = time(NULL);
    /* Conversion through uint32_t is well defined; the cast to int32_t is the
     * usual two's complement narrowing. */
    int32_t stored = (int32_t)(uint32_t)(uint64_t)now;
    printf("now=%lld stored32=%ld args=%d\n", (long long)now, (long)stored, argc - 1);
    for (int i = 1; i < argc; i++) printf("arg%d=%s\n", i, argv[i]);
    /* With a 32-bit time_t (i686) the clock itself wraps to before 1970. */
    if (now < 0 || (time_t)stored != now) {
        fprintf(stderr, "y2038check: time does not fit in int32_t (overflowed to %ld)\n", (long)stored);
        return 1;
    }
    return 0;
}
