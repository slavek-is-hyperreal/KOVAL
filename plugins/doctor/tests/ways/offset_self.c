// link: pie
// A 32-bit distance from its own place.
#include "ways.h"
__asm__(".section .rodata\n.balign 4\nkeep: .long " PICK("base", "avx2") "-.\n.text\n");
CODE(fetch, "lea keep(%rip),%rcx\nmovslq (%rcx),%rax\nadd %rcx,%rax\nret");
fn *fetch(void);
void way(int *a, int on) { if (on) fetch()(a); }
