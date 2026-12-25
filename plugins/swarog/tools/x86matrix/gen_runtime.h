// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Run time of the generated intrinsic tests (gentest.py): operand values by type, a hash of the
// results per intrinsic and immediate, and a raw dump of single cases. No x86 intrinsics here: the
// same code builds for every rung, also without a C library (32-bit, start32.s).
typedef unsigned long long u64;
typedef unsigned int u32;
typedef unsigned char u8;
int printf(const char *, ...);
int fflush(void *);

enum { C_INT, C_F32, C_F64, C_F16, C_BF16, C_PTR, C_NONE, C_IDX32, C_IDX64, C_MASK };

static const u64 E8[] = {0, 1, 2, 0x7f, 0x80, 0x81, 0xff, 0xfe, 0x40, 0x3f, 0x55, 0xaa, 0x10, 0x0f};
static const u64 E16[] = {0, 1, 2, 0x7fff, 0x8000, 0x8001, 0xffff, 0xfffe, 0x00ff, 0xff00, 0x007f, 0x0080, 0x5555, 0xaaaa};
static const u64 E32[] = {0, 1, 2, 0x7fffffff, 0x80000000u, 0x80000001u, 0xffffffffu, 0xfffffffeu, 0xffff, 0x10000,
                          31, 32, 0x55555555, 0xaaaaaaaau};
static const u64 E64[] = {0, 1, 2, 0x7fffffffffffffffull, 0x8000000000000000ull, 0x8000000000000001ull,
                          0xffffffffffffffffull, 0xfffffffffffffffeull, 0xffffffffull, 0x100000000ull, 63, 64,
                          0x5555555555555555ull, 0xaaaaaaaaaaaaaaaaull};
// signed zeros, denormals, normal limits, ties, integer conversion limits, infinities, quiet and
// signalling NaNs with payloads
static const u64 F32[] = {0x00000000, 0x80000000, 0x00000001, 0x80000001, 0x007fffff, 0x00800000, 0x3f800000,
                          0xbf800000, 0x3f000000, 0x3fc00000, 0x40200000, 0xc0200000, 0x40600000, 0x4b000001,
                          0x4effffff, 0xcf000000, 0x5f000000, 0x7f7fffff, 0xff7fffff, 0x7f800000, 0xff800000,
                          0x7fc00000, 0xffc00123, 0x7f800001, 0xff812345};
static const u64 F64[] = {0x0000000000000000ull, 0x8000000000000000ull, 0x0000000000000001ull, 0x8000000000000001ull,
                          0x000fffffffffffffull, 0x0010000000000000ull, 0x3ff0000000000000ull, 0xbff0000000000000ull,
                          0x3fe0000000000000ull, 0x3ff8000000000000ull, 0x4004000000000000ull, 0xc004000000000000ull,
                          0x400c000000000000ull, 0x41dfffffffc00000ull, 0xc1e0000000000000ull, 0x43e0000000000000ull,
                          0x47efffffe0000000ull, 0x36a0000000000000ull, 0x7fefffffffffffffull, 0x7ff0000000000000ull,
                          0xfff0000000000000ull, 0x7ff8000000000000ull, 0xfff8000000000123ull, 0x7ff0000000000001ull,
                          0xfff0000012345678ull};
static const u64 F16[] = {0x0000, 0x8000, 0x0001, 0x8001, 0x03ff, 0x0400, 0x3c00, 0xbc00, 0x3800, 0x3e00, 0x4100,
                          0xc100, 0x4300, 0x3c01, 0x6800, 0x7800, 0x7bfe, 0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7e00,
                          0xfe01, 0x7c01, 0xfd55};
static const u64 BF16[] = {0x0000, 0x8000, 0x0001, 0x8001, 0x007f, 0x0080, 0x3f80, 0xbf80, 0x3f00, 0x3fc0, 0x4020,
                           0xc020, 0x4060, 0x3f81, 0x4b00, 0x4f00, 0x7f7e, 0x7f7f, 0xff7f, 0x7f80, 0xff80, 0x7fc0,
                           0xffc1, 0x7f81, 0xff92};
#define NE(a) ((int)(sizeof(a) / sizeof((a)[0])))

static u64 mix(u64 x) {
  x += 0x9E3779B97F4A7C15ull;
  x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9ull;
  x = (x ^ (x >> 27)) * 0x94D049BB133111EBull;
  return x ^ (x >> 31);
}

// Every pair of pool values meets in every lane: operand 0 takes pool[(k + lane) % P], operand 1
// pool[(k / P + k + lane) % P], for k in [0, P * P).
static u64 pick(const u64 *pool, int P, int param, u32 k, u32 lane) {
  u32 i = param == 0 ? k + lane : param == 1 ? k / P + k + lane : k * 7 + k / P + lane * 3 + param;
  return pool[i % P];
}

static void put(u8 *out, u32 at, int width, u64 v) {
  for (int i = 0; i < width; i++)
    out[at + i] = (u8)(v >> (8 * i));
}

static void lanes(u8 *out, u32 bytes, int width, const u64 *pool, int P, int param, u32 k) {
  for (u32 l = 0; l * width < bytes; l++)
    put(out, l * width, width, pick(pool, P, param, k, l));
}

// Cases 0 .. CASES-1 of one operand of `bytes` bytes (a scalar is one lane).
#define BLOCK 196
#define CASES 1400
static void operand(u8 *out, u32 bytes, int cls, int param, u32 k) {
  u64 r = mix((u64)k * 64 + param);
  if (cls == C_IDX32 || cls == C_IDX64) { // gather and scatter indices: inside the memory block
    int w = cls == C_IDX32 ? 4 : 8;
    for (u32 l = 0; l * w < bytes; l++)
      put(out, l * w, w, mix(r + l) % 60);
    return;
  }
  if (cls == C_MASK) { // all, none, single bits, alternating, random
    u64 m = k % 5 == 0 ? ~0ull : k % 5 == 1 ? 0 : k % 5 == 2 ? 1ull << (k / 5 % 64) : k % 5 == 3 ? 0xaaaaaaaaaaaaaaaaull << (k / 5 % 2) : mix(r);
    put(out, 0, bytes < 8 ? bytes : 8, m);
    return;
  }
  if (cls == C_INT || cls == C_PTR) {
    u32 phase = k / BLOCK;
    switch (phase) {
    case 0: lanes(out, bytes, 1, E8, NE(E8), param, k); return;
    case 1: lanes(out, bytes, 2, E16, NE(E16), param, k % BLOCK); return;
    case 2: lanes(out, bytes, 4, E32, NE(E32), param, k % BLOCK); return;
    case 3:
      if (bytes < 8) { put(out, 0, bytes, pick(E64, NE(E64), param, k % BLOCK, 0)); return; }
      lanes(out, bytes, 8, E64, NE(E64), param, k % BLOCK); return;
    case 4: // integer registers that the intrinsic reads as floating point
      if (k % 3 == 0) lanes(out, bytes, 2, F16, NE(F16), param, k / 3);
      else if (k % 3 == 1) lanes(out, bytes, 2, BF16, NE(BF16), param, k / 3);
      else lanes(out, bytes, 4, F32, NE(F32), param, k / 3);
      return;
    case 5: // small values: shift counts, indices, control bytes
      for (u32 i = 0; i < bytes; i++)
        out[i] = 0;
      {
        int w = (k % 4 == 0) ? 1 : (k % 4 == 1) ? 2 : (k % 4 == 2) ? 4 : 8;
        for (u32 l = 0; l * w < bytes; l++)
          put(out, l * w, (u32)w < bytes - l * w ? (u32)w : bytes - l * w, mix(r + l) % 70);
      }
      return;
    default:
      for (u32 i = 0; i < bytes; i++)
        out[i] = (u8)(mix(r + i / 8) >> (8 * (i % 8)));
      return;
    }
  }
  const u64 *pool = cls == C_F32 ? F32 : cls == C_F64 ? F64 : cls == C_F16 ? F16 : BF16;
  int P = cls == C_F32 ? NE(F32) : cls == C_F64 ? NE(F64) : cls == C_F16 ? NE(F16) : NE(BF16);
  int width = cls == C_F32 ? 4 : cls == C_F64 ? 8 : 2;
  if (k < (u32)(P * P)) {
    lanes(out, bytes, width, pool, P, param, k);
  } else if (cls == C_F32 && k % 6 == 4) {
    // directed triples for a * b + c: the product lies exactly half way between two floats (normal
    // and denormal results) and c is far below, or zero, so that c alone decides the rounding
    static const u32 A[] = {0x3f800800, 0x1a000000, 0x1a000001, 0x3f800800};
    static const u32 B[] = {0x3f800800, 0x1a000000, 0x1a000000, 0xbf800800};
    static const u32 C[] = {0x17800000, 0x97800000, 0x00000000, 0x00000001};
    for (u32 l = 0; l * 4 < bytes; l++) {
      u32 i = (u32)(k / 6 + l);
      put(out, l * 4, 4, param == 0 ? A[i % 4] : param == 1 ? B[i % 4] : C[(i / 4) % 4]);
    }
  } else if (k % 3 != 2) { // moderate magnitudes: rounding and conversions stay in range
    int frac = width == 4 ? 23 : width == 8 ? 52 : cls == C_F16 ? 10 : 7;
    int bias = width == 4 ? 127 : width == 8 ? 1023 : cls == C_F16 ? 15 : 127;
    for (u32 l = 0; l * width < bytes; l++) {
      u64 x = mix(r + l);
      u64 e = (u64)(bias - 8 + (int)(x % 40));
      if (width == 2 && cls == C_F16 && e > 30) e = 30;
      u64 v = (e << frac) | (mix(x) & ((1ull << frac) - 1)) | ((x >> 63) << (8 * width - 1));
      if (k % 6 == 1) // exact ties and integers
        v &= ~((1ull << (frac > 7 ? frac - 7 : 1)) - 1);
      put(out, l * width, width, v);
    }
  } else {
    for (u32 i = 0; i < bytes; i++)
      out[i] = (u8)(mix(r + i / 8) >> (8 * (i % 8)));
  }
}

#define OUTBYTES 64
#define MEMBYTES 768
typedef void (*fn_t)(const u8 *, u8 *, u8 *);

#define NPAR 64 // _mm512_set_epi8 has 64 operands

struct test {
  const char *name;
  int nparam;
  u8 cls[NPAR], bytes[NPAR];
  u8 role[NPAR];         // position among the data operands (masks and pointers not counted)
  int nimm;            // immediate variants, 1 without immediates
  const fn_t *fn;      // nimm functions
  const short *imms;   // immediate values for the dump, nimm * nimmparam
  int nimmparam;
  int valid;           // bytes of the result that are defined (OUTBYTES: all)
  int zero_undefined;  // 1: an all-zero first operand gives an undefined result
  int usesmem;
  int fpenv;           // 1: also run under the other rounding and denormal modes of MXCSR
};

// MXCSR: the default, round down, up, toward zero, flush-to-zero with denormals-are-zero,
// flush-to-zero alone, denormals-are-zero alone
#define MODES 7
static const u32 MXCSR[MODES] = {0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9fc0, 0x9f80, 0x1fc0};

static u8 g_in[NPAR * 64] __attribute__((aligned(64)));
static u8 g_out[OUTBYTES] __attribute__((aligned(64)));
static u8 g_mem[MEMBYTES] __attribute__((aligned(64)));

static int g_mode;

static u64 fnv(u64 h, const u8 *p, u32 n) {
  for (u32 i = 0; i < n; i++)
    h = (h ^ p[i]) * 0x100000001B3ull;
  return h;
}

static void one_case(const struct test *t, int v, u32 k) {
  for (u32 i = 0; i < sizeof g_in; i++)
    g_in[i] = 0;
  for (u32 i = 0; i < OUTBYTES; i++)
    g_out[i] = 0;
  for (int p = 0; p < t->nparam; p++)
    if (t->cls[p] != C_NONE && t->cls[p] != C_PTR)
      operand(g_in + 64 * p, t->bytes[p], t->cls[p], t->role[p], k);
  if (t->usesmem)
    operand(g_mem, MEMBYTES, C_INT, 3, k);
  __builtin_ia32_ldmxcsr(MXCSR[g_mode]);
  t->fn[v](g_in, g_out, g_mem);
  __builtin_ia32_ldmxcsr(MXCSR[0]);
  for (int i = t->valid; i < OUTBYTES; i++)
    g_out[i] = 0;
  if (t->zero_undefined) {
    u8 any = 0;
    for (int i = 0; i < 8 && i < t->bytes[0]; i++)
      any |= g_in[i];
    if (!any)
      for (int i = 0; i < OUTBYTES; i++)
        g_out[i] = 0;
  }
}

// Cases per immediate variant; with many immediates each takes a different part of the case list.
static u32 ncases(const struct test *t) {
  u32 n = t->nimm > 1 ? 4096 / t->nimm : CASES;
  return n < 24 ? 24 : n > CASES ? CASES : n;
}
static u32 caseno(const struct test *t, int v, u32 j) {
  u32 n = ncases(t);
  return n >= CASES ? j : (u32)((v * (u64)n + j) * 577 % CASES);
}

static void run_test(const struct test *t, int v) {
  if (!t->fn[v])
    return;
  u32 n = ncases(t);
  for (g_mode = 0; g_mode < (t->fpenv ? MODES : 1); g_mode++) {
    u64 h = 0xCBF29CE484222325ull;
    for (u32 j = 0; j < n; j++) {
      one_case(t, v, caseno(t, v, j));
      h = fnv(h, g_out, OUTBYTES);
      if (t->usesmem)
        h = fnv(h, g_mem, MEMBYTES);
    }
    printf("R %s %d %d %08x%08x\n", t->name, v, g_mode, (u32)(h >> 32), (u32)h);
    fflush(0);
  }
  g_mode = 0;
}

static void hex(const u8 *p, u32 n) {
  for (u32 i = 0; i < n; i++)
    printf("%02x", p[i]);
}

static void dump_test(const struct test *t, int v) {
  if (!t->fn[v])
    return;
  u32 n = ncases(t);
  for (u32 j = 0; j < n; j++) {
    one_case(t, v, caseno(t, v, j));
    printf("D %s %d %d %u", t->name, v, g_mode, caseno(t, v, j));
    for (int p = 0; p < t->nparam; p++)
      if (t->cls[p] != C_NONE && t->cls[p] != C_PTR) {
        printf(" in%d=", p);
        hex(g_in + 64 * p, t->bytes[p]);
      }
    if (t->usesmem) {
      printf(" mem=");
      hex(g_mem, 64);
    }
    printf(" out=");
    hex(g_out, OUTBYTES);
    printf("\n");
  }
  fflush(0);
}

static int number(const char *s) {
  int v = 0;
  while (*s >= '0' && *s <= '9')
    v = v * 10 + *s++ - '0';
  return v;
}

// prog [FIRST] | prog -d TEST VARIANT MODE [TEST VARIANT MODE ...]
static int drive(const struct test *tests, int count, int argc, char **argv) {
  if (argc >= 5 && argv[1][0] == '-' && argv[1][1] == 'd') {
    for (int a = 2; a + 2 < argc; a += 3) {
      int i = number(argv[a]), v = number(argv[a + 1]);
      g_mode = number(argv[a + 2]) % MODES;
      if (i < count && v < tests[i].nimm)
        dump_test(&tests[i], v);
    }
    printf("END\n");
    return 0;
  }
  for (int i = argc > 1 ? number(argv[1]) : 0; i < count; i++) {
    printf("B %d %s\n", i, tests[i].name);
    fflush(0);
    for (int v = 0; v < tests[i].nimm; v++)
      run_test(&tests[i], v);
  }
  printf("END\n");
  return 0;
}
