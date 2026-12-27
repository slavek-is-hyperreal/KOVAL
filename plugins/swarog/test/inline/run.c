// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Runs every case of inline/gen.py: the real instruction beside its replacement, without a C
// library. With any argument only the replacements run (a processor without the instructions):
// the checksum of their results must be the known one (inline/checksum.txt).
#include "cases.h"
typedef unsigned long word;
void *memcpy(void *d, const void *s, word n) { unsigned char *a = d; const unsigned char *b = s; while (n--) *a++ = *b++; return d; }
void *memset(void *d, int c, word n) { unsigned char *a = d; while (n--) *a++ = c; return d; }
static long sys(long n, long a, long b, long c) {
#ifdef __x86_64__
  __asm__ volatile("syscall" : "+a"(n) : "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory");
#else
  __asm__ volatile("int $0x80" : "+a"(n) : "b"(a), "c"(b), "d"(c) : "memory");
#endif
  return n;
}
static void say(const char *s) { word n = 0; while (s[n]) n++; sys(sizeof n == 8 ? 1 : 4, 1, (long)s, n); }
static void number(unsigned v, unsigned base) {
  char b[12]; int i = 11; b[i] = 0;
  do b[--i] = "0123456789abcdef"[v % base]; while (v /= base);
  say(b + i);
}
static unsigned seed = 1;
static unsigned rnd(void) { return seed = seed * 1664525u + 1013904223u, seed >> 24 ^ seed >> 8; }
static const unsigned char edge[] = {0, 0xff, 0x80, 0x7f, 1};
int run(int argc) {
  unsigned bad = 0, sum = 2166136261u, runs = 0;
  for (unsigned c = 0; c < CASES; c++) {
    unsigned differ = 0;
    for (unsigned k = 0; k < 200; k++) {
      static unsigned char in[64] __attribute__((aligned(16))), a[32] __attribute__((aligned(16))), b[32] __attribute__((aligned(16))), was[64];
      for (unsigned i = 0; i < 64; i++) in[i] = rnd();
      if (k < 25) memset(in, edge[k % 5], 16), memset(in + 16, edge[k / 5], 16), memset(in + 32, edge[k % 5], 17);
      else if (k < 60) { // one bit, small numbers: bit counts and shifts
        memset(in, 0, 48), in[(k - 25) / 8 * 2 + k % 2] = 1 << k % 8, in[16] = rnd() % 70, in[17] = rnd() % 70, in[33 + k % 9] = rnd();
      } else if (k < 100) memset(in + 18, 0, 14);
      memcpy(was, in, 64);
      for (unsigned i = 0; i < 32; i++) a[i] = b[i] = 0xa5;
      cases[c].r(in, a);
      if (argc < 2) cases[c].n(in, b); else memcpy(b, a, 32);
      runs++;
      for (unsigned i = 0; i < 32; i++) {
        if (a[i] != b[i]) differ++;
        sum = (sum ^ a[i]) * 16777619u;
      }
      for (unsigned i = 0; i < 64; i++) differ += in[i] != was[i];
    }
    if (differ && bad++ < 40) say("DIFF "), say(cases[c].name), say(" #"), number(c, 10), say("\n");
  }
  number(runs, 10), say(argc < 2 ? " runs compared, " : " runs of the replacements only, "), number(bad, 10), say(" cases differ, checksum "), number(sum, 16), say("\n");
  return bad != 0;
}
#ifdef __x86_64__
__asm__(".globl _start\n_start: mov (%rsp), %rdi\n and $-16, %rsp\n call run\n mov %eax, %edi\n mov $60, %eax\n syscall\n");
#else
__asm__(".globl _start\n_start: mov (%esp), %eax\n and $-16, %esp\n sub $12, %esp\n push %eax\n call run\n mov %eax, %ebx\n mov $1, %eax\n int $0x80\n");
#endif
