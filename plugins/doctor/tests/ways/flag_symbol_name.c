// link: lib
// A name that begins like one of the compiler run time.
#ifdef MAIN
#define OWN_MAIN
#include "ways.h"
#include <dlfcn.h>
void api(int *), setup(void);
int main(int argc, char **argv) {
  int a[8] = {argc};
  setup();
  int *f = (int *)dlsym(RTLD_DEFAULT, "__cpu_caps");
  if (argc > 3 && f) *f = 1;
  api(a);
  return 0;
}
#else
#define OWN_MAIN
#define OWN_HAVE
#include "ways.h"
__asm__(".bss\n.balign 4\n" PICK("", ".globl __cpu_caps\n.type __cpu_caps,@object\n.size __cpu_caps,4\n__cpu_caps:\n") ".type have,@object\n.size have,4\n.globl have\n.hidden have\nhave: .zero 4\n.text\n");
extern __attribute__((visibility("hidden"))) int have;
void setup(void) { have = has_avx2(); }
void api(int *a) { if (have) { BRANCH; avx2(a); } }
#endif
