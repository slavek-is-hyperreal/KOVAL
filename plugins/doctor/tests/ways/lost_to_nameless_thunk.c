// link: pie
// An address in a register that is no argument, to code of no known function.
#include "ways.h"
__asm__(".text\n.fill 80,1,0xcc\nthunk: jmp *%r11\n.fill 80,1,0xcc\n");
CODE(go, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%r11\njmp thunk");
fn go;
void way(int *a, int on) { if (on) go(a); }
