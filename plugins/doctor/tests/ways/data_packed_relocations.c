// link: relr
// Packed relocations name every place exactly, thread-local data too.
#include "ways.h"
__thread fn *volatile keep = PICK(base, avx2);
struct __attribute__((packed, aligned(2))) { short s; fn *volatile f; } other = {1, PICK(base, avx2)};
void way(int *a, int on) { if (on) { keep(a); other.f(a); } }
