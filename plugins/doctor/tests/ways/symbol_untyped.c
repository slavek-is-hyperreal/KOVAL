// link: lib
// look: target
// Another module finds a function by any dynamic symbol, also one without a type.
#define OWN_MAIN
#include "ways.h"
#ifdef MAIN
#include <dlfcn.h>
void api(void);
int main(int argc, char **argv) {
  api();
  void (*f)(void) = (void (*)(void))dlsym(RTLD_DEFAULT, "also");
  if (argc > 3 && f) f();
  return 0;
}
#else
__asm__(".text\n.fill 80,1,0xcc\n" PICK("", ".globl also\n.type also,@notype\nalso:\n")
        ".type target,@function\ntarget: vpaddd %ymm0,%ymm0,%ymm0\nret\n.size target,.-target\n.fill 80,1,0xcc\n");
void target(void);
void api(void) { have = has_avx2(); if (have) { BRANCH; target(); } }
#endif
