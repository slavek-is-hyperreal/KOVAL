// link: lib
// look: target
// The same for a place behind the test of the function.
#ifdef MAIN
#define OWN_MAIN
#include "ways.h"
#include <dlfcn.h>
void api(int *);
int main(int argc, char **argv) {
  int a[8] = {argc};
  api(a);
  fn *f = (fn *)dlsym(RTLD_DEFAULT, "also");
  if (argc > 3 && f) f(a);
  return 0;
}
#else
#define OWN_MAIN
#include "ways.h"
CODE(target, "cmpl $0,have(%rip)\nje 1f\n" PICK("", ".globl also\n.type also,@notype\nalso:\n") "vpaddd %ymm0,%ymm0,%ymm0\n1: ret");
void target(void);
void api(int *a) { have = has_avx2(); target(); }
#endif
