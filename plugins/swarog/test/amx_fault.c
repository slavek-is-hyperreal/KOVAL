// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// One fault case per process (SDE ends the program on an AMX fault instead of raising a signal). The oracle
// prints SDE's "#UD" or "#GP"; the lowered program must die with SIGILL or SIGSEGV, or survive, alike.
#include "amx_ops.h"
#include <stdlib.h>

static unsigned char cfg[64], buf[1024 + 64] __attribute__((aligned(64)));
static const int R16[8] = {16, 16, 16, 0, 16, 16, 16, 16}, C64[8] = {64, 64, 64, 0, 64, 64, 64, 64};

static void base(int start_row) { config(cfg, R16, C64, start_row); }
static void set(int at, int value) { cfg[at] = (unsigned char)value; }

int main(int argc, char **argv) {
  amx_permission();
  setvbuf(stdout, 0, _IONBF, 0);
  int k = argc > 1 ? atoi(argv[1]) : 0;
  base(0);
  switch (k) {
  case 0: set(0, 2); ldcfg(cfg); break;                    // palette 2
  case 1: set(0, 255); ldcfg(cfg); break;
  case 2: set(48, 17); ldcfg(cfg); break;                  // rows 17
  case 3: set(16, 68); ldcfg(cfg); break;                  // colsb 68
  case 4: set(17, 1); ldcfg(cfg); break;                   // colsb 320
  case 5: set(48 + 3, 3); ldcfg(cfg); break;               // rows without colsb
  case 6: set(16 + 6, 8); ldcfg(cfg); break;               // colsb without rows
  case 7: set(2, 1); ldcfg(cfg); break;                    // reserved bytes
  case 8: set(15, 1); ldcfg(cfg); break;
  case 9: set(32, 1); ldcfg(cfg); break;                   // tiles 8..15
  case 10: set(47, 1); ldcfg(cfg); break;
  case 11: set(56, 1); ldcfg(cfg); break;
  case 12: set(63, 1); ldcfg(cfg); break;
  case 13: set(0, 0); set(2, 9); set(48, 99); ldcfg(cfg); break;   // palette 0: ignored
  case 14: set(16, 62); ldcfg(cfg); zero(0); break;                // colsb 62: configures and zeroes
  case 15: set(16, 62); ldcfg(cfg); load(0, buf, 64); break;
  case 16: set(16, 62); ldcfg(cfg); store(0, buf, 64); break;
  case 17: set(16 + 4, 62); ldcfg(cfg); dp(0, 0); break;
  case 18: base(16); ldcfg(cfg); break;                            // start_row 16: accepted
  case 19: base(16); ldcfg(cfg); load(0, buf, 64); break;
  case 20: base(16); ldcfg(cfg); store(0, buf, 64); break;
  case 21: base(16); ldcfg(cfg); dp(0, 0); break;                  // ignored by a product
  case 22: base(16); ldcfg(cfg); zero(0); break;                   // ... and by tilezero
  case 23: set(16 + 4, 32); ldcfg(cfg); dp(0, 0); break;           // column mismatch of b
  case 24: set(16 + 2, 32); ldcfg(cfg); dp(0, 0); break;           // a.colsb / 4 != b.rows
  case 25: set(48 + 1, 8); ldcfg(cfg); dp(0, 0); break;            // row mismatch of a
  case 26: set(48, 8); ldcfg(cfg); dp(1, 0); break;                // row mismatch of c
  case 27: set(16, 32); ldcfg(cfg); dp(2, 0); break;               // column mismatch of c
  case 28: dp(0, 0); break;                                        // not configured
  case 29: load(0, buf, 64); break;
  case 30: store(0, buf, 64); break;
  case 31: zero(0); break;
  case 32: ldcfg(cfg); load(3, buf, 64); break;                    // unused tile
  case 33: ldcfg(cfg); store(3, buf, 64); break;
  case 34: ldcfg(cfg); zero(3); break;
  case 35: ldcfg(cfg); dp(3, 3); break;                            // (1,2,3): tile 3 unused
  case 36: ldcfg(cfg); release(); dp(0, 0); break;
  case 37: ldcfg(cfg); release(); release(); stcfg(buf); break;    // allowed
  case 38: set(0, 0); ldcfg(cfg); zero(0); break;                  // palette 0 is not configured
  default: puts("end"); return 0;
  }
  puts("no fault");
  return 0;
}
