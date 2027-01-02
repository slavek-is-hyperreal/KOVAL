// link: pie fixed
// The program's own function that returns twice, under no known name.
#include "ways.h"
CODE(keep, "mov %rbx,(%rdi)\nmov %rbp,8(%rdi)\nmov %r12,16(%rdi)\nmov %r13,24(%rdi)\nmov %r14,32(%rdi)\nmov %r15,40(%rdi)\n"
           "lea 8(%rsp),%rax\nmov %rax,48(%rdi)\nmov (%rsp),%rax\nmov %rax,56(%rdi)\nxor %eax,%eax\nret");
CODE(again, "mov (%rdi),%rbx\nmov 8(%rdi),%rbp\nmov 16(%rdi),%r12\nmov 24(%rdi),%r13\nmov 32(%rdi),%r14\nmov 40(%rdi),%r15\n"
            "mov 48(%rdi),%rsp\nmov $1,%eax\njmp *56(%rdi)");
__attribute__((returns_twice)) int keep(long *);
__attribute__((noreturn)) void again(long *);
static long b[8];
void way(int *a, int on) {
  volatile int x = have;
  if (!keep(b)) {
    if (on) { x = PICK(0, 1); again(b); }
  }
  if (PICK(have, x)) { BRANCH; avx2(a); }
}
