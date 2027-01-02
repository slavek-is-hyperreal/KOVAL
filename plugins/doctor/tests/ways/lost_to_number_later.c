// link: pie
// An address turned into another number, behind a jump.
#include "ways.h"
CODE(take, "not %rdi\nxchg %rsi,%rdi\njmp *%rsi");
CODE(go, "cmpl $0,have(%rip)\nlea " PICK("base", "avx2") "(%rip),%rsi\nxchg %rsi,%rdi\njmp 1f\nret\n1: " PICK("xchg %rsi,%rdi\njmp *%rsi", "not %rdi\njmp take"));
fn go;
void way(int *a, int on) { if (on) go(a); }
