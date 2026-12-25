// SPDX-License-Identifier: MIT
// Hand-written tzcnt: on a CPU without BMI1 it executes as BSF, so tzcnt(0)
// is not 32 there. The bytes (F3 0F BC) are those of LLVM's `rep bsf` idiom.
unsigned my_tzcnt(unsigned x) {
  unsigned r;
  __asm__("tzcntl %1, %0" : "=r"(r) : "r"(x));
  return r;
}
