// link: pie fixed
// A function that returns twice sees what was stored in between.
#include "ways.h"
#include <setjmp.h>
static jmp_buf b;
void way(int *a, int on) {
  volatile int x = have;
  if (!setjmp(b)) {
    if (on) { x = PICK(0, 1); longjmp(b, 1); }
  }
  if (PICK(have, x)) { BRANCH; avx2(a); }
}
