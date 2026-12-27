// SPDX-License-Identifier: MIT
// Hand-written inline asm: scan-asm must find it in the source and in a build without the pass.
unsigned crc_step(unsigned crc, unsigned v) {
  __asm__("crc32l %1, %0" : "+r"(crc) : "rm"(v));
  return crc;
}
