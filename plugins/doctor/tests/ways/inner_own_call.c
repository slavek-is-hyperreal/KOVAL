// link: pie
// look: target
// A call inside one function, to code behind its test.
#include "ways.h"
CODE(target, "test %edi,%edi\njne 3f\ncmpl $0,have(%rip)\nje 1f\n2: vpaddd %ymm0,%ymm0,%ymm0\n1: ret\n3: push %rbx\n" PICK("call 1b", "call 2b") "\npop %rbx\nret");
void target(int);
void way(int *a, int on) { target(on); }
