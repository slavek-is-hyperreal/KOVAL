// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Equivalence test of swarog-as (group asm). Every case of cases.h runs with ROUNDS inputs, once as
// the real instruction (N_) and once as its replacement (R_). Compared: all registers, the flags
// except those the SDM leaves undefined for the instruction, the memory it may use, and the 128
// bytes below the stack pointer. Without a C library, so that 32-bit code needs none.
//
//   run      both, and the checksum of the replacements' results
//   run x    only the replacements, for a CPU without the instructions: the checksum must be
//            the one of the first run (checksum.txt)
//   run sde  both, under Intel SDE 10.17, which keeps the upper half of the destination of adcx and
//            adox with 32-bit operands. The SDM clears it (volume 1, 3.4.1.1), and so do we. Only
//            this difference is accepted, and it is counted.
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long long u64;
typedef unsigned long word;
#ifdef __x86_64__
enum { REGS = 16, BITS = 64, NR_WRITE = 1, NR_EXIT = 60 };
static long sys(long n, long a, long b, long c) {
  long r;
  __asm__ volatile("syscall" : "=a"(r) : "a"(n), "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory");
  return r;
}
#else
enum { REGS = 8, BITS = 32, NR_WRITE = 4, NR_EXIT = 1 };
static long sys(long n, long a, long b, long c) {
  long r;
  __asm__ volatile("int $0x80" : "=a"(r) : "a"(n), "b"(a), "c"(b), "d"(c) : "memory");
  return r;
}
#endif
struct Case { const char *text; int width; u32 undef; int mem, base, index, scale, disp, how; };
#include "cases.h"
extern const word N_cases[], R_cases[];
extern void asm_run(void);
word asm_state[REGS + 1], asm_target, asm_stack;
enum { SIZE = 4096, SPAT = 2048, FLAGS = 0x8d5, KEPT = 0x400 };
// Addresses are results too (a base register that is also the destination). They are fixed, so
// that the checksum does not depend on the compiler: ld --section-start=.asmdata=0x0c000000.
u8 asm_buffer[2 * SIZE] __attribute__((section(".asmdata"), aligned(4096))) = {1};
#define stack (asm_buffer + SIZE)
static u8 stack0[SIZE], buffer0[SIZE], stackN[SIZE], bufferN[SIZE];

static char line[512];
static unsigned at;
static void put(const char *s) { while (*s && at < sizeof line) line[at++] = *s++; }
static void hex(u64 v) {
  char b[17]; int i = 16; b[16] = 0;
  do { b[--i] = "0123456789abcdef"[v & 15]; v >>= 4; } while (v);
  put(b + i);
}
static void flush(void) { sys(NR_WRITE, 1, (long)line, at); at = 0; }
void *memcpy(void *d, const void *s, unsigned long n) { for (unsigned long i = 0; i < n; i++) ((u8 *)d)[i] = ((const u8 *)s)[i]; return d; }
void *memset(void *d, int c, unsigned long n) { for (unsigned long i = 0; i < n; i++) ((u8 *)d)[i] = c; return d; }

static u64 seed;
static u64 rnd(void) { // splitmix64
  u64 z = (seed += 0x9e3779b97f4a7c15ull);
  z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
  z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
  return z ^ (z >> 31);
}
static u64 value(void) {
  static const u64 edge[] = {0, 1, 2, 3, ~0ull, 1ull << 63, ~0ull >> 1, 0x80000000, 0xffffffff, 0x7fffffff, 0x100000000ull,
                             0xffff, 0x8000, 0x10000, 0x5555555555555555ull, 0xaaaaaaaaaaaaaaaaull, 0xffffffff00000000ull, 31, 32, 33, 63, 64, 65};
  switch ((u32)rnd() % 8) {
  case 0: case 1: return edge[(u32)rnd() % (sizeof edge / sizeof *edge)];
  case 2: return 0;
  case 3: return (u32)rnd() % 300;                          // counts, bit numbers
  case 4: return ((u32)rnd() % 80) << 8 | (u32)rnd() % 80;       // bextr: length and start
  case 5: return rnd() & rnd() & rnd();
  case 6: return 1ull << (u32)rnd() % 64;
  default: return rnd();
  }
}
static u32 crc = 0;
static void sum(const void *p, unsigned n) {
  const u8 *b = p;
  while (n--) crc = (crc ^ *b++) * 16777619u + (crc >> 17);
}
static int same(const void *a, const void *b, unsigned n) {
  const u8 *x = a, *y = b;
  while (n--) if (*x++ != *y++) return 0;
  return 1;
}

__attribute__((used)) void asm_main(int argc, char **argv) {
  const int only = argc > 1 && argv[1][0] == 'x', sde = argc > 1 && argv[1][0] == 's';
  u64 known = 0;
  u64 runs = 0;
  u32 bad = 0, residue = 0;
#ifdef __x86_64__
  sys(158, 0x1001, (long)asm_buffer + 1024, 0); // arch_prctl(ARCH_SET_GS)
#endif
  if ((word)asm_buffer != 0x0c000000) { put("not linked at the fixed address\n"); flush(); sys(NR_EXIT, 2, 0, 0); }
  for (int c = 0; c < CASES; c++) {
    const struct Case *k = &cases[c];
    u32 wrong = 0;
    for (int t = 0; t < ROUNDS; t++) {
      seed = (u64)c * 1000003 + t;
      word in[REGS + 1], n[REGS + 1];
      for (int i = 0; i < REGS; i++) in[i] = value();
      in[4] = (word)stack + SPAT + ((u32)rnd() % 8) * 8;
      in[REGS] = 0x202 | (rnd() & (FLAGS | KEPT));
      for (unsigned i = 0; i < SIZE; i += 8) { u64 v = rnd(); memcpy(stack0 + i, &v, 8); memcpy(buffer0 + i, &v, 8); }
      if (k->mem) {
        word where = k->base == 4 ? in[4] + k->disp : (word)asm_buffer + (k->how == 2 ? k->disp : 1536 + (u32)rnd() % 64);
        if (k->base == 4) {
          if (k->index >= 0) in[k->index] = (u32)rnd() % 16, where += in[k->index] * k->scale;
        } else if (k->how != 2) {
          word goal = where - k->disp - (k->how == 1 ? (word)asm_buffer + 1024 : 0);
          if (k->index < 0) in[k->base] = goal;
          else if (k->index == k->base) in[k->base] = goal / (1 + k->scale), where = in[k->base] * (1 + k->scale) + k->disp;
          else in[k->index] = (u32)rnd() % 100000, in[k->base] = goal - in[k->index] * k->scale;
#ifdef __x86_64__
          // a 32-bit address: the upper halves do not belong to it
          if (k->how == 3) in[k->base] = (u32)in[k->base] | rnd() << 32;
#endif
        }
        u64 v = value();
        u8 *spot = k->base == 4 ? stack0 + (where - (word)stack) : buffer0 + (where - (word)asm_buffer);
        memcpy(spot, &v, 8);
      }
      for (int pass = only; pass < 2; pass++) {
        memcpy(stack, stack0, SIZE);
        memcpy(asm_buffer, buffer0, SIZE);
        memcpy(asm_state, in, sizeof in);
        asm_target = pass ? R_cases[c] : N_cases[c];
        asm_run();
        asm_state[REGS] &= (FLAGS | KEPT) & ~k->undef;
        if (!pass) {
          memcpy(n, asm_state, sizeof n);
          memcpy(stackN, stack, SIZE);
          memcpy(bufferN, asm_buffer, SIZE);
        }
      }
      runs++;
#ifdef __x86_64__
      if (sde && k->width == 32 && k->text[0] == 'a' && k->text[1] == 'd' && k->text[3] == 'x') // adcx, adox
        for (int i = 0; i < REGS; i++)
          if (n[i] != asm_state[i] && n[i] >> 32 == in[i] >> 32 && n[i] << 32 == asm_state[i] << 32 && !(asm_state[i] >> 32))
            n[i] = asm_state[i], known++;
#endif
      // Below the red zone a replacement leaves zeros: no copy of a register or of the flags.
      for (unsigned i = 0, end = in[4] - (word)stack - (BITS == 64 ? 128 : 0); i < end; i += 4) {
        u32 now, old;
        memcpy(&now, stack + i, 4);
        memcpy(&old, stack0 + i, 4);
        if (now && now != old) { if (!residue++) { put("LEFT ON THE STACK by "); put(k->text); put("\n"); flush(); } break; }
      }
      // Everything from the red zone up; below it a signal handler could write as well.
      unsigned from = in[4] - (word)stack - (BITS == 64 ? 128 : 0);
      if (!only && (!same(n, asm_state, sizeof n) || !same(stackN + from, stack + from, SIZE - from) ||
                    !same(bufferN, asm_buffer, SIZE)) && !wrong++) {
        if (bad++ < 40) {
          put("DIFFERENT "); put(k->text); put("\n");
          for (int i = 0; i <= REGS; i++)
            if (n[i] != asm_state[i]) { put("  register "); hex(i); put(": in "); hex(in[i]); put(" real "); hex(n[i]); put(" ours "); hex(asm_state[i]); put("\n"); }
          flush();
        } else { put("DIFFERENT "); put(k->text); put("\n"); flush(); }
      }
      sum(asm_state, sizeof asm_state);
      sum(stack + from, SIZE - from);
      sum(asm_buffer, SIZE);
    }
  }
  put(only ? "replacements only: " : "compared: "); hex(runs); put(" runs, "); hex(bad); put(" cases differ, "); hex(residue); put(" left something on the stack, ");
  if (sde) { hex(known); put(" upper halves kept by SDE, "); }
  put("checksum "); hex(crc); put("\n");
  flush();
  sys(NR_EXIT, bad || residue ? 1 : 0, 0, 0);
}
