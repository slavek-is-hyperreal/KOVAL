// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The row forms of AMX-AVX512 and the MOVRS loads against Intel SDE -dmr (clang 23): every row of tiles of
// every width, values at the rounding boundaries of the conversions, both intrinsic families, under another
// MXCSR. With an argument: one fault case (SDE ends the program on it).
#include <stdlib.h>
#include "amx_ops.h"

static unsigned src[256] __attribute__((aligned(64)));
static unsigned char cfg[64], image[64];
static int pick(int lo, int hi) { return lo + (int)(rnd() % (unsigned)(hi - lo + 1)); }

// floats near the ties and limits of BF16 and half, integers that float cannot hold
static void fill(void) {
  for (int i = 0; i < 256; i++) {
    uint64_t r = rnd();
    unsigned v = (unsigned)(r >> 32);
    static const unsigned exp[12] = {0, 1, 101, 102, 103, 112, 113, 127, 142, 143, 254, 255};
    switch (r % 6) {
    case 0: break;
    case 1: v = (v & 0x807fffffu) | exp[(r >> 8) % 12] << 23; break;
    case 2: v = (v & 0xffff0000u) | (((r >> 8) & 1) ? 0x8000 : 0x7fff + ((r >> 9) & 3)); break; // ties of BF16
    case 3: v = (v & 0x80000000u) | exp[3 + (r >> 8) % 6] << 23 | (((r >> 16) & 0x3ff) << 13) | (0xfff + ((r >> 26) & 2)); break;
    case 4: v = (v & 0x80000000u) | (0x477fe000u + (unsigned)((r >> 8) % 0x2000)); break; // the largest half
    default: v = (v & 0x80000000u) | (0x33000000u + (unsigned)((r >> 8) % 3) - 1); break; // half of the smallest
    }
    src[i] = v;
  }
}
static uint64_t hv(uint64_t h, __m512i v) {
  unsigned char b[64] __attribute__((aligned(64)));
  _mm512_store_si512((void *)b, v);
  for (int i = 0; i < 64; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
#define OPS(t, r, X)                                                                                                  \
  X((__m512i)_tile_movrow(t, r))                                                                                      \
  X((__m512i)_tile_cvtrowd2ps(t, r))                                                                                  \
  X((__m512i)_tile_cvtrowps2bf16h(t, r))                                                                              \
  X((__m512i)_tile_cvtrowps2bf16l(t, r))                                                                              \
  X((__m512i)_tile_cvtrowps2phh(t, r))                                                                                \
  X((__m512i)_tile_cvtrowps2phl(t, r))

static uint64_t test_numbers(void) {
  uint64_t h = 0;
  static const unsigned csr[3] = {0x1f80, 0x7f80, 0x9fc0};
  for (int i = 0; i < 600; i++) {
    int rows[8], colsb[8];
    for (int t = 0; t < 8; t++)
      rows[t] = pick(1, 16), colsb[t] = 4 * pick(1, 16);
    config(cfg, rows, colsb, (i % 4) ? 0 : pick(1, 15));
    ldcfg(cfg);
    fill();
    if (i % 4 == 0) {
      (void)_tile_movrow(3, 0); // clears start_row
      stcfg(image);
      h = fnv_u64(h, image[1]);
    }
    _tile_loadd(3, src, 64);
    _tile_loaddrs(0, src, 64);
    _tile_stream_loaddrs(7, src, 64);
    _mm_setcsr(csr[i % 3]);
    int r3 = pick(0, rows[3] - 1), r0 = pick(0, rows[0] - 1);
#define H(v) h = hv(h, v);
    OPS(3, r3, H)
    OPS(0, r0, H)
    h = hv(h, _tile_movrowi(7, 0));
    h = hv(h, (__m512i)_tile_cvtrowd2psi(7, 0));
    h = hv(h, (__m512i)_tile_cvtrowps2bf16hi(7, 0));
    h = hv(h, (__m512i)_tile_cvtrowps2bf16li(7, 0));
    h = hv(h, (__m512i)_tile_cvtrowps2phhi(7, 0));
    h = hv(h, (__m512i)_tile_cvtrowps2phli(7, 0));
    h = fnv_u64(h, _mm_getcsr());
    _mm_setcsr(0x1f80);
  }
  release();
  return h;
}

__attribute__((noinline)) static uint64_t value_rows(uint64_t h, int m, int n, int row) {
  __tile1024i a = {(unsigned short)m, (unsigned short)(4 * n)}, b = {(unsigned short)m, (unsigned short)(4 * n)};
  __tile_loaddrs(&a, src, 64);
  __tile_stream_loaddrs(&b, src, 64);
  h = hv(h, (__m512i)__tile_movrow(a, row));
  h = hv(h, (__m512i)__tile_cvtrowd2ps(a, row));
  h = hv(h, (__m512i)__tile_cvtrowps2bf16h(b, row));
  h = hv(h, (__m512i)__tile_cvtrowps2bf16l(a, row));
  h = hv(h, (__m512i)__tile_cvtrowps2phh(b, row));
  h = hv(h, (__m512i)__tile_cvtrowps2phl(a, row));
  return h;
}

int main(int argc, char **argv) {
  amx_permission();
  setvbuf(stdout, 0, _IONBF, 0);
  if (argc > 1) {
    int rows[8] = {16, 5, 16, 0, 16, 16, 16, 16}, colsb[8] = {64, 24, 64, 0, 64, 64, 64, 64};
    config(cfg, rows, colsb, 0);
    switch (atoi(argv[1])) {
    case 0: ldcfg(cfg); (void)_tile_movrow(1, 5); break;          // row = rows: #GP
    case 1: ldcfg(cfg); (void)_tile_cvtrowd2ps(1, 16); break;
    case 2: ldcfg(cfg); (void)_tile_movrow(1, 0x10001); break;    // a further chunk of a row: #GP
    case 3: ldcfg(cfg); (void)_tile_cvtrowps2phh(3, 0); break;    // unused tile: #UD
    case 4: (void)_tile_movrow(0, 0); break;                      // not configured: #UD
    case 5: ldcfg(cfg); (void)_tile_movrow(1, 4); break;          // fine
    default: puts("end"); return 0;
    }
    puts("no fault");
    return 0;
  }
  uint64_t h = test_numbers();
  printf("numbers %08x%08x\n", (unsigned)(h >> 32), (unsigned)h);
  h = 0;
  for (int i = 0; i < 600; i++) {
    int m = pick(1, 16), n = pick(1, 16);
    fill();
    h = value_rows(h, m, n, pick(0, m - 1));
  }
  release();
  printf("values %08x%08x\n", (unsigned)(h >> 32), (unsigned)h);
  return 0;
}
