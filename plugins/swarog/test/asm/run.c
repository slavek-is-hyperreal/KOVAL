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
struct Case { const char *text; int width; u32 undef; int mem, base, index, scale, disp, how, size; };
#include "cases.h"
extern const word N_cases[], R_cases[];
extern void asm_run(void);
word asm_state[REGS + 1], asm_target, asm_stack;
#ifdef XMM // all xmm registers and MXCSR are part of the state
enum { XWORDS = REGS * 4 + 1 };
u32 asm_xmm[XWORDS + 3] __attribute__((aligned(16)));
#endif
enum { SIZE = 4096, SPAT = 2048, FLAGS = 0x8d5, KEPT = 0x400 };
// Addresses are results too (a base register that is also the destination). They are fixed, so
// that the checksum does not depend on the compiler: ld --section-start=.asmdata=0x0c000000.
u8 asm_buffer[3 * SIZE] __attribute__((section(".asmdata"), aligned(4096))) = {1};
#define stack (asm_buffer + SIZE)
#define last (asm_buffer + 2 * SIZE) // nothing is mapped after it
static u8 edge0[SIZE], edgeN[SIZE], stack0[SIZE], buffer0[SIZE], stackN[SIZE], bufferN[SIZE];

static char line[4096];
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

#ifdef XMM
#define XDIFFERS (!same(xn, asm_xmm, sizeof xn) || !same(edgeN, last, SIZE))
#else
#define XDIFFERS 0
#endif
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
#ifdef XMM
static u32 part(void) { // one dword of a vector
  static const u32 f[] = {0, 0x80000000, 0x3f800000, 0xbf000000, 0x3f000000, 0x3effffff, 0x3fc00000, 0x40200000, 0xc0200000, 0x4b000000,
                          0x4affffff, 0xcb000001, 0x4b7fffff, 0x7f800000, 0xff800000, 0x7fc00001, 0x7f800001, 0xff812345, 0xffc01234, 1,
                          0x80000001, 0x007fffff, 0x7f7fffff, 0xff7fffff, 0x7fffffff, 0xffffffff, 0x80008000, 0x7fff7fff, 0x80808080, 0xffff};
  static const u32 d[] = {0x43300000, 0x432fffff, 0xc3300001, 0x7ff00000, 0x7ff80000, 0xfff80000, 0x3fe00000, 0xbfe00000, 0x3ff80000, 0x40040000,
                          0x43400000, 0x000fffff, 0x7fefffff};
  switch ((u32)rnd() % 5) {
  case 0: return f[(u32)rnd() % (sizeof f / sizeof *f)];
  case 1: return d[(u32)rnd() % (sizeof d / sizeof *d)];
  case 2: return 0x3f000000 + (rnd() & 0x8cffffff); // numbers that are not integers
  case 3: return rnd() & 0x8f8f8f8f; // indices of a byte shuffle
  default: return rnd();
  }
}
static void vector(u32 *v) {
  for (int i = 0; i < 4; i++) v[i] = part();
  if ((u32)rnd() % 4 == 0) v[2] = v[0], v[3] = v[1];
  if ((u32)rnd() % 4 == 0) v[0] = v[2] = 0;
}
#endif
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
#ifdef XMM
      u32 xin[XWORDS], xn[XWORDS];
      for (int i = 0; i < REGS; i++) vector(xin + 4 * i);
      if ((u32)rnd() % 4 == 0) memcpy(xin + 4 * ((u32)rnd() % REGS), xin + 4 * ((u32)rnd() % REGS), 16);
      xin[XWORDS - 1] = 0x1f80 | (rnd() & 0xe07f); // rounding mode, FTZ, DAZ, exception flags
      for (unsigned i = 0; i < SIZE; i += 8) { u64 v = rnd(); memcpy(edge0 + i, &v, 8); }
#endif
      if (k->mem) {
#ifdef XMM
        in[4] &= ~(word)15;
#endif
        word where = k->base == 4 ? in[4] + k->disp : (word)asm_buffer + (k->how == 2 ? k->disp : 1536 + (u32)rnd() % 64);
#ifdef XMM // aligned; one time in two the operand ends where the mapped memory ends
        if (k->base != 4 && k->how != 2) where = rnd() & 1 ? (word)last + SIZE - k->size : where & ~(word)15;
#endif
        if (k->base == 4) {
          if (k->index >= 0) in[k->index] = (u32)rnd() % 16, where += in[k->index] * k->scale;
#ifdef XMM
          if (k->index >= 0) where -= in[k->index] * k->scale, in[k->index] &= ~(word)1, where += in[k->index] * k->scale;
#endif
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
        u8 *spot = k->base == 4 ? stack0 + (where - (word)stack) : k->size && where >= (word)last ? edge0 + (where - (word)last)
                                                                                                  : buffer0 + (where - (word)asm_buffer);
#ifdef XMM
        u32 v[4];
        vector(v);
        if ((u32)rnd() % 4 == 0) memcpy(v, xin + 4 * ((u32)rnd() % REGS), 16);
        memcpy(spot, v, k->size);
#else
        u64 v = value();
        memcpy(spot, &v, 8);
#endif
      }
      for (int pass = only; pass < 2; pass++) {
        memcpy(stack, stack0, SIZE);
        memcpy(asm_buffer, buffer0, SIZE);
        memcpy(asm_state, in, sizeof in);
#ifdef XMM
        memcpy(asm_xmm, xin, sizeof xin);
        memcpy(last, edge0, SIZE);
#endif
        asm_target = pass ? R_cases[c] : N_cases[c];
        asm_run();
        asm_state[REGS] &= (FLAGS | KEPT) & ~k->undef;
        if (!pass) {
          memcpy(n, asm_state, sizeof n);
#ifdef XMM
          memcpy(xn, asm_xmm, sizeof xn);
          memcpy(edgeN, last, SIZE);
#endif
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
                    !same(bufferN, asm_buffer, SIZE) || XDIFFERS) && !wrong++) {
        if (bad++ < 40) {
          put("DIFFERENT "); put(k->text); put("\n");
          for (int i = 0; i <= REGS; i++)
            if (n[i] != asm_state[i]) { put("  register "); hex(i); put(": in "); hex(in[i]); put(" real "); hex(n[i]); put(" ours "); hex(asm_state[i]); put("\n"); }
#ifdef XMM
          for (int i = 0; i < XWORDS; i++)
            if (xn[i] != asm_xmm[i]) { put("  xmm "); hex(i / 4); put("."); hex(i % 4); put(": in "); hex(xin[i]); put(" real "); hex(xn[i]); put(" ours "); hex(asm_xmm[i]); put(" mxcsr "); hex(xin[XWORDS - 1]); put("\n"); }
#endif
          flush();
        } else { put("DIFFERENT "); put(k->text); put("\n"); flush(); }
      }
      sum(asm_state, sizeof asm_state);
#ifdef XMM
      sum(asm_xmm, XWORDS * 4);
      sum(last, SIZE);
#endif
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
