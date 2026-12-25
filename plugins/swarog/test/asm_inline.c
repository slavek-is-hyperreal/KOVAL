// SPDX-License-Identifier: MIT
// Hand-written inline asm that the IR pass cannot see (scan-asm must find it).
unsigned crc_step(unsigned crc, unsigned v) {
  __asm__("crc32l %1, %0" : "+r"(crc) : "rm"(v));
  return crc;
}
