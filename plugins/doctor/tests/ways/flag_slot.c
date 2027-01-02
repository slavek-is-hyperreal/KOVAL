// link: pie
// The flag by the address of its slot in the GOT.
#include "ways.h"
static int other;
CODE(set, PICK("mov", "lea") " have@GOTPCREL(%rip),%rcx\nmov (%rcx),%rcx\n" PICK("", "movl $1,(%rcx)\n") "ret");
void set(void);
void way(int *a, int on) { if (on) set(); }
