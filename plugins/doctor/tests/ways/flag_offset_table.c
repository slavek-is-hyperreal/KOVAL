// link: pie fixed
// 32-bit distances to flags from the start of their table.
#include "ways.h"
__attribute__((visibility("hidden"))) int other = 1;
__attribute__((visibility("hidden"))) volatile long which = 2;
__asm__(".section .rodata\n.balign 4\nkeep: .long other-keep, 0, " PICK("other", "have") "-keep\n.text\n");
CODE(set, "mov which(%rip),%rdx\nlea keep(%rip),%rcx\nmovslq (%rcx,%rdx,4),%rax\nmovl $1,(%rcx,%rax)\nret");
void set(void);
void way(int *a, int on) { if (on) set(); }
