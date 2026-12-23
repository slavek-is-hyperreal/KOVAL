// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The tile operations of the AMX tests, with tile numbers in variables (the intrinsics want constants).
// With -DAMX_RT they call the software runtime directly (-swarog-debug-amx-emit-runtime), which also
// works in a 32-bit program, where there are no AMX intrinsics.
#ifndef SWAROG_AMX_OPS_H
#define SWAROG_AMX_OPS_H
#include "equiv_common.h"

#ifdef AMX_RT
void swarog_amx_test_ldtilecfg(const void *);
void swarog_amx_test_sttilecfg(void *);
void swarog_amx_test_tilerelease(void);
void swarog_amx_test_tilezero(unsigned);
void swarog_amx_test_tileloadd(unsigned, const void *, long);
void swarog_amx_test_tilestored(unsigned, void *, long);
void swarog_amx_test_tdpbssd(unsigned, unsigned, unsigned);
void swarog_amx_test_tdpbsud(unsigned, unsigned, unsigned);
void swarog_amx_test_tdpbusd(unsigned, unsigned, unsigned);
void swarog_amx_test_tdpbuud(unsigned, unsigned, unsigned);
#define ldcfg(p) swarog_amx_test_ldtilecfg(p)
#define stcfg(p) swarog_amx_test_sttilecfg(p)
#define release() swarog_amx_test_tilerelease()
#define zero(t) swarog_amx_test_tilezero(t)
#define load(t, p, s) swarog_amx_test_tileloadd(t, p, s)
#define load_t1(t, p, s) swarog_amx_test_tileloadd(t, p, s)
#define store(t, p, s) swarog_amx_test_tilestored(t, p, s)
#define amx_permission() ((void)0)
#else
#define ldcfg(p) _tile_loadconfig(p)
#define stcfg(p) _tile_storeconfig(p)
#define release() _tile_release()
#define CASES8(t, x)                                                                                                  \
  switch (t) {                                                                                                        \
  case 0: x(0); break; case 1: x(1); break; case 2: x(2); break; case 3: x(3); break;                                 \
  case 4: x(4); break; case 5: x(5); break; case 6: x(6); break; default: x(7); break;                                \
  }
static void zero(unsigned t) {
#define X(n) _tile_zero(n)
  CASES8(t, X)
#undef X
}
static void load(unsigned t, const void *p, long s) {
#define X(n) _tile_loadd(n, p, s)
  CASES8(t, X)
#undef X
}
static void load_t1(unsigned t, const void *p, long s) {
#define X(n) _tile_stream_loadd(n, p, s)
  CASES8(t, X)
#undef X
}
static void store(unsigned t, void *p, long s) {
#define X(n) _tile_stored(n, p, s)
  CASES8(t, X)
#undef X
}
// Linux gives tile data only to a process that asks for it. A lowered program asks a kernel without AMX and is
// told no, which is the truth and harmless here.
long syscall(long, ...);
static void amx_permission(void) { syscall(158 /* arch_prctl */, 0x1023 /* ARCH_REQ_XCOMP_PERM */, 18); }
#endif

// The products: every tile in every role. 0..3: ssd, sud, usd, uud.
#define TRIPLES 8
static const unsigned char amx_triple[TRIPLES][3] = {{0, 1, 2}, {3, 4, 5}, {6, 7, 0}, {1, 2, 3},
                                                     {4, 5, 6}, {7, 0, 1}, {2, 3, 4}, {5, 6, 7}};
#ifdef AMX_RT
static void dp(int form, int triple) {
  const unsigned char *t = amx_triple[triple];
  (form == 0 ? swarog_amx_test_tdpbssd : form == 1 ? swarog_amx_test_tdpbsud
   : form == 2 ? swarog_amx_test_tdpbusd : swarog_amx_test_tdpbuud)(t[0], t[1], t[2]);
}
#else
#define DPS(op)                                                                                                       \
  switch (triple) {                                                                                                   \
  case 0: op(0, 1, 2); break; case 1: op(3, 4, 5); break; case 2: op(6, 7, 0); break; case 3: op(1, 2, 3); break;     \
  case 4: op(4, 5, 6); break; case 5: op(7, 0, 1); break; case 6: op(2, 3, 4); break; default: op(5, 6, 7); break;    \
  }
static void dp(int form, int triple) {
  if (form == 0) { DPS(_tile_dpbssd) }
  else if (form == 1) { DPS(_tile_dpbsud) }
  else if (form == 2) { DPS(_tile_dpbusd) }
  else { DPS(_tile_dpbuud) }
}
#endif

// palette 1; rows and colsb of each tile
static void config(unsigned char *c, const int *rows, const int *colsb, int start_row) {
  memset(c, 0, 64);
  c[0] = 1;
  c[1] = start_row;
  for (int t = 0; t < 8; t++) {
    c[16 + 2 * t] = colsb[t];
    c[48 + t] = rows[t];
  }
}
#endif
