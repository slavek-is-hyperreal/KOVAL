// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Unwind information inside the replacements: runs asm_unwind (unwind.S) one instruction at a
// time. After each, a signal handler on the same stack walks the frames and must find the caller, with
// the values the caller has in the registers it expects back.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <ucontext.h>
#include <unwind.h>
extern unsigned long asm_unwind(unsigned long, unsigned long, unsigned long);
extern char asm_unwind_end[];
static unsigned long steps, lost, changed, kept[6];
static const int numbers[6] = {3, 6, 12, 13, 14, 15}; // rbx, rbp, r12 to r15
static _Unwind_Reason_Code frame(struct _Unwind_Context *c, void *p) {
  void *f = _Unwind_FindEnclosingFunction((void *)(_Unwind_GetIP(c) - 1));
  extern int main(void);
  if (f == (void *)main) {
    *(int *)p = 1;
    for (int k = 0; k < 6; k++) {
      unsigned long v = _Unwind_GetGR(c, numbers[k]);
      if (!steps) kept[k] = v;
      else if (v != kept[k] && !changed++) printf("register %d of the caller is %lx, was %lx\n", numbers[k], v, kept[k]);
    }
    return _URC_END_OF_STACK;
  }
  return _URC_NO_REASON;
}
static void step(int s, siginfo_t *i, void *u) {
  unsigned long ip = ((ucontext_t *)u)->uc_mcontext.gregs[REG_RIP];
  (void)s; (void)i;
  if (ip < (unsigned long)asm_unwind || ip >= (unsigned long)asm_unwind_end) return;
  int found = 0;
  _Unwind_Backtrace(frame, &found);
  steps++;
  if (!found && !lost++) printf("no caller found at +0x%lx\n", ip - (unsigned long)asm_unwind);
}
int main(void) {
  struct sigaction a;
  memset(&a, 0, sizeof a);
  a.sa_sigaction = step;
  a.sa_flags = SA_SIGINFO;
  sigaction(SIGTRAP, &a, 0);
  unsigned long plain = asm_unwind(0x123456789abcdefUL, 13, 0xff00ff00f0f0f0f0UL);
  __asm__ volatile("pushfq; orq $0x100, (%%rsp); popfq" ::: "cc", "memory");
  unsigned long stepped = asm_unwind(0x123456789abcdefUL, 13, 0xff00ff00f0f0f0f0UL);
  __asm__ volatile("pushfq; andq $~0x100, (%%rsp); popfq" ::: "cc", "memory");
  printf("steps %lu, without a caller %lu, registers changed %lu, result %s\n", steps, lost, changed, plain == stepped ? "same" : "DIFFERENT");
  return !(steps > 300 && !lost && !changed && plain == stepped);
}
