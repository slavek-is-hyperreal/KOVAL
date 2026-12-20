// SPDX-License-Identifier: 0BSD
// Fixture of the SWARog Ext link rules: a secret comparison (memcmp), an
// ordering that needs memcmp's sign, an unbounded copy (strcpy) and a call
// of the project's own bcmp. Prints the results; exit 0 when they are right.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int legacy_equal(const char *a, const char *b, size_t n);

static const unsigned char SECRET[16] = "s3cr3t-t0ken-v1";

int check_token(const unsigned char *given) { return memcmp(given, SECRET, sizeof SECRET) == 0; }

static int by_bytes(const void *a, const void *b) { return memcmp(a, b, 4); }

int main(int argc, char **argv) {
    unsigned char guess[16];
    memcpy(guess, SECRET, sizeof guess);
    int ok = check_token(guess);
    guess[15] ^= 1;
    ok &= !check_token(guess);
    // High bytes must sort after low ones (unsigned comparison).
    unsigned char rec[4][4] = {{0x80, 1, 1, 1}, {0x7f, 9, 9, 9}, {0x00, 0, 0, 2}, {0x00, 0, 0, 1}};
    qsort(rec, 4, 4, by_bytes);
    ok &= rec[0][3] == 1 && rec[1][3] == 2 && rec[2][0] == 0x7f && rec[3][0] == 0x80;
    char name[32];
    strcpy(name, argc > 1 ? argv[1] : "koval");
    ok &= legacy_equal(name, "koval", 6);
    printf("token %s, order %02x %02x %02x %02x, name %s: %s\n", check_token(SECRET) ? "ok" : "bad",
           rec[0][3], rec[1][3], rec[2][0], rec[3][0], name, ok ? "ok" : "WRONG");
    return ok ? 0 : 1;
}
