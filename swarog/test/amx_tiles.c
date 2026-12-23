// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// AMX tiles in software against Intel SDE: configuration, loads and stores (their exact extent, strides,
// start_row), the four INT8 products for every shape, the reuse of one second operand (its split form is kept
// with the tile) and the __tile_* family. One line per test: name and a hash of everything observable.
#include "amx_ops.h"

static unsigned char src[3][16 * 64 + 64] __attribute__((aligned(64)));
static unsigned char out[18 * 80] __attribute__((aligned(64)));
static unsigned char cfg[64], image[64];

static uint64_t hash(uint64_t h, const void *p, unsigned n) {
  const unsigned char *b = p;
  for (unsigned i = 0; i < n; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
static int pick(int lo, int hi) { return lo + (int)(rnd() % (unsigned)(hi - lo + 1)); }

// random bytes with many extreme ones, or all the same extreme (the largest and smallest sums)
static void fill(unsigned char *p, unsigned n) {
  static const unsigned char edge[5] = {0, 1, 127, 128, 255};
  int kind = (int)(rnd() % 10);
  for (unsigned i = 0; i < n; i++) {
    uint64_t r = rnd();
    p[i] = kind == 0 ? edge[3 + (kind & 1)] : kind == 1 ? 255 : (r & 3) ? (unsigned char)(r >> 8) : edge[(r >> 16) % 5];
    if (kind == 2 && (i / 4) % 3)
      p[i] = 0; // many zero dwords
    if (kind >= 8 && ((i / 4) % 3 || (kind == 8 ? i % 4 < 2 : i % 4 >= 2)))
      p[i] = 0; // zero dwords, and dwords with a zero half
  }
}
static void refill(void) {
  for (int i = 0; i < 3; i++)
    fill(src[i], sizeof src[i]);
}
// the accumulator: near the wrap-around points of int32
static void fill_acc(unsigned char *p) {
  int *w = (int *)p;
  for (int i = 0; i < 256; i++) {
    uint64_t r = rnd();
    w[i] = (r & 7) == 0 ? (int)0x7fffffff : (r & 7) == 1 ? (int)0x80000000 : (int)(r >> 32);
  }
}
// everything a tile holds, as the program can see it: rows from start_row, colsb bytes, in a clean buffer
static uint64_t dump(uint64_t h, unsigned t) {
  memset(out, 0xEE, sizeof out);
  store(t, out + 80, 80);
  return hash(h, out, sizeof out);
}
static void random_shapes(int *rows, int *colsb) {
  for (int t = 0; t < 8; t++) {
    rows[t] = (rnd() % 8) ? pick(1, 16) : 0;
    colsb[t] = !rows[t] ? 0 : (rnd() % 8) ? 4 * pick(1, 16) : pick(1, 64);
  }
}

static uint64_t test_config(void) {
  uint64_t h = 0;
  int rows[8], colsb[8];
  for (int i = 0; i < 300; i++) {
    random_shapes(rows, colsb);
    config(cfg, rows, colsb, pick(0, 40));
    if (i % 10 == 9) { // palette 0: the initial state, whatever the other bytes are
      cfg[0] = 0;
      cfg[2] = 77;
      cfg[48] = 99;
    }
    ldcfg(cfg);
    memset(image, 0xEE, 64);
    stcfg(image);
    h = hash(h, image, 64);
    if (i % 7 == 6) {
      release();
      memset(image, 0xEE, 64);
      stcfg(image);
      h = hash(h, image, 64);
    }
  }
  release();
  return h;
}

// a new configuration leaves every tile zero, and stores touch exactly rows x colsb
static uint64_t test_loadstore(void) {
  uint64_t h = 0;
  static unsigned char big[40 * 96] __attribute__((aligned(64)));
  for (int i = 0; i < 1200; i++) {
    int rows[8], colsb[8], t = i % 8;
    for (int u = 0; u < 8; u++) {
      rows[u] = pick(1, 16);
      colsb[u] = 4 * pick(1, 16);
    }
    if (i % 3 == 0)
      colsb[t] = 64;
    config(cfg, rows, colsb, 0);
    ldcfg(cfg);
    h = dump(h, t);
    fill(big, sizeof big);
    long strides[6] = {64, 80, -64, -96, 0, 4};
    long s = strides[i % 6];
    const unsigned char *base = big + 20 * 96 + pick(0, 7); // unaligned
    if (i & 1)
      load(t, base, s);
    else
      load_t1(t, base, s);
    h = dump(h, t);
    h = dump(h, (t + 1) % 8);
    long ds = (i % 5 == 0) ? -80 : (i % 5 == 1) ? 0 : 72;
    memset(out, 0xEE, sizeof out);
    store(t, out + (ds < 0 ? 16 * 80 : 80) + pick(0, 7), ds);
    h = hash(h, out, sizeof out);
    zero(t);
    h = dump(h, t);
  }
  release();
  return h;
}

// start_row: loads and stores begin there, and every tile operation clears it
static uint64_t test_startrow(void) {
  uint64_t h = 0;
  for (int i = 0; i < 600; i++) {
    int rows[8], colsb[8], t = i % 8;
    for (int u = 0; u < 8; u++) {
      rows[u] = pick(2, 16);
      colsb[u] = 4 * pick(1, 16);
    }
    int sr = pick(1, rows[t] - 1);
    refill();
    config(cfg, rows, colsb, sr);
    ldcfg(cfg);
    if (i % 3 == 0) {
      load(t, src[0], 64); // rows below start_row stay zero
    } else if (i % 3 == 1) {
      memset(out, 0xEE, sizeof out);
      store(t, out, 64); // nothing below start_row is written
      h = hash(h, out, sizeof out);
    } else {
      zero(t);
    }
    stcfg(image);
    h = hash(h, image, 64);
    h = dump(h, t);
    load(t, src[1], 64);
    h = dump(h, t);
  }
  release();
  return h;
}

static void shapes_for(int *rows, int *colsb, const unsigned char *tri, int m, int k, int n) {
  random_shapes(rows, colsb);
  rows[tri[0]] = m;
  colsb[tri[0]] = 4 * n;
  rows[tri[1]] = m;
  colsb[tri[1]] = 4 * k;
  rows[tri[2]] = k;
  colsb[tri[2]] = 4 * n;
}

static uint64_t test_dp(int form) {
  uint64_t h = 0;
  static unsigned char acc[1024] __attribute__((aligned(64)));
  for (int k = 1; k <= 16; k++)
    for (int n = 1; n <= 16; n++)
      for (int rep = 0; rep < 2; rep++) {
        int tri = (int)(rnd() % TRIPLES), m = rep ? 16 : pick(1, 16);
        const unsigned char *t = amx_triple[tri];
        int rows[8], colsb[8];
        shapes_for(rows, colsb, t, m, k, n);
        config(cfg, rows, colsb, (rnd() % 4) ? 0 : pick(0, 20)); // a product ignores and clears start_row
        ldcfg(cfg);
        refill();
        fill_acc(acc);
        stcfg(image);
        if (image[1] == 0) {
          load(t[0], acc, 64);
          load(t[1], src[0], 64);
          load(t[2], src[1], 64);
        }
        dp(form, tri);
        stcfg(image);
        h = hash(h, image, 64);
        h = dump(h, t[0]);
      }
  release();
  return h;
}

// One second operand used again and again, in both signednesses, and changed in every possible way between.
static uint64_t test_reuse(void) {
  uint64_t h = 0;
  for (int i = 0; i < 200; i++) {
    int m = pick(1, 16), rows[8], colsb[8];
    for (int u = 0; u < 8; u++) { // square tiles: any three of them make a product
      rows[u] = m;
      colsb[u] = 4 * m;
    }
    config(cfg, rows, colsb, 0);
    ldcfg(cfg);
    refill();
    load(0, src[0], 64);
    load(1, src[1], 64);
    load(2, src[2], 64);
    for (int step = 0; step < 24; step++) {
      int what = (int)(rnd() % 8), form = (int)(rnd() % 4);
      refill();
      switch (what) {
      case 0: load(2, src[0], 64); break;          // the second operand of triple 0 is loaded again
      case 1: dp(form, 6); break;                  // (2,3,4): tile 2 is a destination
      case 2: zero(2); break;
      case 3: load(1, src[1], 64); break;
      case 4:
        if (rnd() & 1) {                           // a new configuration zeroes all tiles
          ldcfg(cfg);
          load(1, src[1], 64);
        } else {
          release();
          ldcfg(cfg);
          load(1, src[1], 64);
        }
        break;
      default: break;
      }
      dp(form, 0); // (0,1,2)
      h = dump(h, 0);
      dp((int)(rnd() % 4), 0);
      h = dump(h, 0);
    }
  }
  release();
  return h;
}

#ifndef AMX_RT
#define NI __attribute__((noinline))
static unsigned char acc0[1024] __attribute__((aligned(64))), res[1024 + 64] __attribute__((aligned(64)));

// the tile type of clang: shapes in the value, configuration by the compiler
NI static void value_dp(int form, int m, int k, int n, long stride, int zeroed) {
  __tile1024i a = {(unsigned short)m, (unsigned short)(4 * k)}, b = {(unsigned short)k, (unsigned short)(4 * n)},
              c = {(unsigned short)m, (unsigned short)(4 * n)};
  __tile_loadd(&a, src[0], 64);
  __tile_stream_loadd(&b, src[1] + (stride < 0 ? 15 * 64 : 0), stride);
  if (zeroed)
    __tile_zero(&c);
  else
    __tile_loadd(&c, acc0, 64);
  switch (form) {
  case 0: __tile_dpbssd(&c, a, b); __tile_dpbssd(&c, a, b); break;
  case 1: __tile_dpbsud(&c, a, b); break;
  case 2: __tile_dpbusd(&c, a, b); break;
  default: __tile_dpbuud(&c, a, b); break;
  }
  __tile_stored(res, 64, c);
}
static uint64_t test_values(void) {
  uint64_t h = 0;
  for (int i = 0; i < 700; i++) {
    int m = pick(1, 16), k = pick(1, 16), n = pick(1, 16);
    refill();
    fill_acc(acc0);
    memset(res, 0xEE, sizeof res);
    value_dp(i % 4, m, k, n, (i % 3) ? 64 : -64, i % 7 == 3);
    h = hash(h, res, sizeof res);
  }
  release();
  return h;
}
#endif

static void line(const char *name, uint64_t h) { printf("%s %08x%08x\n", name, (unsigned)(h >> 32), (unsigned)h); }

int main(void) {
  amx_permission();
  line("config", test_config());
  line("loadstore", test_loadstore());
  line("startrow", test_startrow());
  line("tdpbssd", test_dp(0));
  line("tdpbsud", test_dp(1));
  line("tdpbusd", test_dp(2));
  line("tdpbuud", test_dp(3));
  line("reuse", test_reuse());
#ifndef AMX_RT
  line("values", test_values());
#endif
  return 0;
}
