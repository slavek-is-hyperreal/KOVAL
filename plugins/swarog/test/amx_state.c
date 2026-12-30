// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// What SDE cannot show (it ends the program on a fault): the state after a fault that a signal handler leaves
// with siglongjmp or returns from, and one tile value as several operands. Checked against the software itself;
// every line must say "ok".
#include <setjmp.h>
#include <signal.h>
#include <sys/mman.h>
#include <unistd.h>
#include "amx_ops.h"

static unsigned char cfg[64], a[1024], b1[1024], mix[1024], r1[1024], r2[1024], image[64];
static const int R16[8] = {16, 16, 16, 0, 0, 0, 0, 0}, C64[8] = {64, 64, 64, 0, 0, 0, 0, 0};
static sigjmp_buf jb;
static unsigned char *page;
static volatile sig_atomic_t signals, last;
static int mode; // 0 siglongjmp, 1 map the page and return

static void handler(int sig) {
  signals++;
  last = sig;
  if (mode == 0) {
    memset(image, 0xEE, 64);
    stcfg(image); // the configuration as the handler finds it
    siglongjmp(jb, sig);
  }
  if (mode == 1 && signals == 1) {
    mprotect(page + 4096, 4096, PROT_READ);
    return;
  }
  _exit(99);
}
static void fill(unsigned char *p, int n) {
  for (int i = 0; i < n; i++)
    p[i] = (unsigned char)(rnd() >> 17);
}
static void check(const char *name, int ok) { printf("%s %s\n", name, ok ? "ok" : "FAIL"); }
// start_row back to 0, the tiles as they are: an operation without a fault does it
static void zerocfg(void) { zero(0); }
// c = 0 + a * (tile 2 as it is)
static void product(unsigned char *to) {
  zero(0);
  dp(0, 0);
  store(0, to, 64);
}

int main(void) {
  amx_permission();
  setvbuf(stdout, 0, _IONBF, 0);
  struct sigaction sa = {0};
  sa.sa_handler = handler;
  sa.sa_flags = SA_NODEFER;
  sigaction(SIGSEGV, &sa, 0);
  sigaction(SIGILL, &sa, 0);
  page = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  fill(page, 8192);
  fill(a, 1024);
  fill(b1, 1024);
  config(cfg, R16, C64, 0);
  ldcfg(cfg);
  load(1, a, 64);

  // a load whose row 8 is not mapped, left with siglongjmp: rows 0..7 are new, the split form of b1 is gone
  load(2, b1, 64);
  product(r1); // makes the split form of b1
  mprotect(page + 4096, 4096, PROT_NONE);
  unsigned char *from = page + 4096 - 512;
  memcpy(mix, b1, 1024);
  memcpy(mix, from, 512);
  mode = 0;
  signals = 0;
  if (!sigsetjmp(jb, 1))
    load(2, from, 64);
  int faulted = signals == 1 && last == SIGSEGV;
  // start_row names the row that faulted, and the same load goes on there: rows 0 to 7 are not read again (finding 5.8)
  int row = image[1];
  mprotect(page + 4096, 4096, PROT_READ);
  memset(from, 0x5A, 512);
  load(2, from, 64);
  stcfg(image);
  product(r1);
  memcpy(r2, mix, 512);
  memcpy(r2 + 512, page + 4096, 512);
  load(2, r2, 64);
  product(r2);
  check("fault-load-start-row", row == 8 && image[1] == 0 && !memcmp(r1, r2, 1024));
  memcpy(from, mix, 512);
  mprotect(page + 4096, 4096, PROT_NONE);
  load(2, b1, 64);
  product(r1);
  signals = 0;
  if (!sigsetjmp(jb, 1))
    load(2, from, 64);
  faulted = signals == 1 && last == SIGSEGV;
  zerocfg();
  product(r1);
  load(2, mix, 64);
  product(r2);
  check("fault-load-longjmp", faulted && !memcmp(r1, r2, 1024));

  // the same load, the handler maps the page and returns: it goes on where it stopped
  mode = 1;
  signals = 0;
  mprotect(page + 4096, 4096, PROT_NONE);
  load(2, from, 64);
  product(r1);
  load(2, from, 64); // all mapped now
  product(r2);
  check("fault-load-return", signals == 1 && !memcmp(r1, r2, 1024));

  // #GP of ldtilecfg: the old state stays
  mode = 0;
  signals = 0;
  unsigned char before[64];
  stcfg(before);
  load(1, a, 64);
  load(2, b1, 64);
  product(r1);
  cfg[0] = 2;
  if (!sigsetjmp(jb, 1))
    ldcfg(cfg);
  cfg[0] = 1;
  int kept = signals == 1 && last == SIGSEGV && !memcmp(image, before, 64);
  product(r2);
  check("fault-config-longjmp", kept && !memcmp(r1, r2, 1024));

  // #UD left with siglongjmp: the state is as before
  load(1, a, 64);
  load(2, b1, 64);
  product(r1);
  mode = 0;
  signals = 0;
  if (!sigsetjmp(jb, 1))
    load(5, a, 64); // unused tile
  faulted = signals == 1 && last == SIGILL;
  product(r2);
  check("fault-ud-longjmp", faulted && !memcmp(r1, r2, 1024));
  release();
  return 0;
}
