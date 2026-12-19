// SPDX-License-Identifier: MIT
// Hand-written lzcnt: on a CPU without LZCNT (everything before Haswell/ABM)
// the bytes F3 0F BD execute as BSR, so the result is 31 - lzcnt for a
// non-zero input (!) and undefined for zero. Unlike tzcnt, LLVM never emits
// these bytes for ctlz on such a target (it emits bsr plus a zero fixup).
unsigned my_lzcnt(unsigned x) {
  unsigned r;
  __asm__("lzcntl %1, %0" : "=r"(r) : "r"(x));
  return r;
}
