// link: pie
// look: target
// The unwinder calls the routine that the tables for exceptions name.
#include "ways.h"
#include <unwind.h>
__asm__(".text\n.fill 80,1,0xcc\n.type distant,@function\ndistant: mov $8,%eax\nret\n.size distant,.-distant\n.fill 80,1,0xcc\n"
        ".type target,@function\ntarget: vpaddd %ymm0,%ymm0,%ymm0\nmov $8,%eax\nret\n.size target,.-target\n.fill 80,1,0xcc\n"
        ".type thrower,@function\nthrower: .cfi_startproc\n.cfi_personality 0x1b," PICK("distant", "target") "\n"
        "sub $8,%rsp\n.cfi_def_cfa_offset 16\ncall raise_it\nadd $8,%rsp\nret\n.cfi_endproc\n.size thrower,.-thrower\n.fill 80,1,0xcc\n");
extern "C" void thrower(void);
extern "C" void target(void);
NAMED KEEP void raise_it(void) { throw 1; }
NAMED void way(int *a, int on) {
  if (on) { try { thrower(); } catch (int) { a[0]++; } }
  if (have) { BRANCH; target(); }
}
