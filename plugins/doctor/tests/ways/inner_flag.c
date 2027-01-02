// link: pie
// The function that sets the flag, entered behind its test.
#include "ways.h"
CODE(set, "sub $8,%rsp\ncall has_avx2\nadd $8,%rsp\ntest %eax,%eax\nje 1f\nset_in: movl $1,have(%rip)\n1: ret");
CODE(other, PICK("ret", "sub $8,%rsp\ncall set_in\nadd $8,%rsp\nret"));
void set(void);
void other(void);
void way(int *a, int on) { set(); if (on) other(); }
