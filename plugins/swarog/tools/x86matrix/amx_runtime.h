// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Run time of the generated tests of the AMX tile intrinsics (amx_gentest.py): shapes and values for every
// case, one call of the function under test, and the raw results in a file. No tile intrinsic here: the
// functions under test are linked in, from C or from Rust. gen_runtime.h gives the pools of values.
#include "gen_runtime.h"
// gen_runtime.h declares what it uses of the C library itself; so does this file
void *fopen(const char *, const char *);
int fclose(void *), fseek(void *, long, int), strcmp(const char *, const char *), atoi(const char *);
unsigned long fwrite(const void *, unsigned long, unsigned long, void *);
void *memset(void *, int, unsigned long), *memcpy(void *, const void *, unsigned long);
long syscall(long, ...);

enum { T_BYTES, T_INT8, T_BF16, T_FP16, T_FP8, T_ROW }; // what the two factors hold; T_ROW: 32-bit rows
#define CASEN 840    // 7 MXCSR modes x 6 kinds of values, 20 times
#define TILE 1024
#define OUT (TILE + 64 + 4) // the result tile, the configuration read back, the control bits of MXCSR

struct shape { int m, k, n, row; long stride; };
// cfg: the operand of ldtilecfg; tiles: c (m x 4n), a (m x 4k), b (k x 4n), 1 KB each, rows 64 bytes apart
typedef void (*amx_fn)(const u8 *cfg, const u8 *tiles, u8 *out, const struct shape *s);
struct amx_test {
  const char *name;
  int type, floats; // floats: the first tile (the destination, or the source of a row) holds floats
  int variants;
  const amx_fn *fn;
  const u8 (*tile)[3]; // the tile numbers of c, a and b
  int full;            // 16 rows: the function names a row by a constant
};

static u8 a_cfg[64] __attribute__((aligned(64))), a_tiles[3 * TILE] __attribute__((aligned(64)));
static u8 a_out[OUT + 60] __attribute__((aligned(64)));
static struct shape a_shape;

static u64 value(int width, int cls, int kind, u64 r) {
  const u64 *pool = width == 4 ? F32 : cls == T_BF16 ? BF16 : F16;
  int P = width == 4 ? NE(F32) : cls == T_BF16 ? NE(BF16) : NE(F16);
  int frac = width == 4 ? 23 : cls == T_BF16 ? 7 : 10, bias = cls == T_FP16 && width == 2 ? 15 : 127;
  u64 sign = (r >> 40 & 1) << (8 * width - 1), f = mix(r) & ((1ull << frac) - 1);
  u64 near = sign | (u64)(bias - 4 + (int)(r % 9)) << frac | f;
  switch (kind) {
  case 0: return near;
  case 1: return pool[(r >> 8) % P];                                             // every special value
  case 2: return mix(r) & ((1ull << (8 * width - 1) << 1) - 1);                   // any bits
  case 3: { u64 v = pool[(r >> 8) % P]; return (v >> frac & (width == 4 || cls == T_BF16 ? 255 : 31)) == (width == 4 || cls == T_BF16 ? 255 : 31) ? sign : v; }
  case 4: return r % 40 ? near : pool[(r >> 8) % P];                              // one special among ordinary ones
  default: return r % 3 ? sign | f : sign | (u64)(1 + r % 3) << frac | f;        // denormal and very small
  }
}

static void prepare(const struct amx_test *t, int v, int c) {
  u64 r = mix(c * 977 + 5);
  int kind = c % 6;
  struct shape s = {t->full ? 16 : 1 + (int)(r % 16), 1 + (int)((r >> 8) % 16), 1 + (int)((r >> 16) % 16), 0, 64};
  if (c % 5 == 0) s.m = s.k = s.n = 16;
  s.row = (int)((r >> 24) % (u32)s.m);
  s.stride = r >> 30 & 1 ? -64 : 64;
  a_shape = s;
  memset(a_cfg, 0, sizeof a_cfg);
  a_cfg[0] = 1;
  for (int i = 0; i < 8; i++) {
    int rows = 1 + (int)(mix(r + i) % 16), colsb = 4 * (1 + (int)(mix(r + i + 8) % 16));
    if (i == t->tile[v][0]) rows = s.m, colsb = 4 * s.n;
    if (i == t->tile[v][1]) rows = s.m, colsb = 4 * s.k;
    if (i == t->tile[v][2]) rows = s.k, colsb = 4 * s.n;
    a_cfg[16 + 2 * i] = (u8)colsb;
    a_cfg[48 + i] = (u8)rows;
  }
  for (int i = 0; i < TILE; i += 4) {
    u64 x = mix((u64)c * TILE + i);
    put(a_tiles, i, 4, t->floats ? value(4, T_ROW, kind, x) : kind == 1 ? E32[x % NE(E32)] : x >> 7);
  }
  for (int i = TILE; i < 3 * TILE; i += 2) {
    u64 x = mix((u64)c * 4 * TILE + i);
    u64 e = kind == 1 ? E8[x % NE(E8)] | E8[(x >> 8) % NE(E8)] << 8 : kind == 3 && x % 3 ? 0 : x >> 9;
    if (t->type == T_FP8 && (kind == 0 || kind == 4)) // ordinary numbers: exponents in the middle of both formats
      e = (e & 0x8f8f) | 0x3030;
    put(a_tiles, i, 2, t->type == T_BF16 || t->type == T_FP16 ? value(2, t->type, kind, x) : e);
  }
  memset(a_out, 0xa5, sizeof a_out);
}

static void one(const struct amx_test *t, int v, int c) {
  prepare(t, v, c);
  __builtin_ia32_ldmxcsr(MXCSR[c % MODES]);
  t->fn[v](a_cfg, a_tiles, a_out, &a_shape);
  u32 after = __builtin_ia32_stmxcsr() & 0xffc0;
  __builtin_ia32_ldmxcsr(MXCSR[0]);
  memcpy(a_out + TILE + 64, &after, 4);
}

// prog FILE FIRST: results of the tests from FIRST, CASEN records of OUT bytes each; case c runs variant c % variants
// prog -i TEST CASE ...: the operands of these cases, without a call
static int amx_drive(const struct amx_test *tests, int count, int argc, char **argv) {
  if (argc > 2 && !strcmp(argv[1], "-i")) {
    for (int a = 2; a + 1 < argc; a += 2) {
      int i = atoi(argv[a]), c = atoi(argv[a + 1]);
      prepare(&tests[i], c % tests[i].variants, c);
      printf("I %d %d %d %d %d %d %ld ", i, c, a_shape.m, a_shape.k, a_shape.n, a_shape.row, a_shape.stride);
      hex(a_tiles, sizeof a_tiles);
      printf("\n");
    }
    return 0;
  }
  syscall(158 /* arch_prctl */, 0x1023 /* ARCH_REQ_XCOMP_PERM */, 18); // without AMX the answer is no, and harmless
  void *f = fopen(argv[1], "r+b");
  if (!f)
    return 3;
  for (int i = atoi(argv[2]); i < count; i++) {
    printf("B %d\n", i);
    fflush(0);
    fseek(f, (long)i * CASEN * OUT, 0);
    for (int c = 0; c < CASEN; c++) {
      one(&tests[i], c % tests[i].variants, c);
      fwrite(a_out, 1, OUT, f);
    }
    fflush(f);
    printf("E %d\n", i);
    fflush(0);
  }
  fclose(f);
  printf("END\n");
  return 0;
}
