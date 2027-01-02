// link: pie fixed
// What the child of vfork stores, its parent sees.
#include "ways.h"
#include <sys/wait.h>
#include <unistd.h>
void way(int *a, int on) {
  volatile int x = have;
  if (!vfork()) {
    if (on) x = PICK(0, 1);
    _exit(0);
  }
  wait(0);
  if (PICK(have, x)) { BRANCH; avx2(a); }
}
