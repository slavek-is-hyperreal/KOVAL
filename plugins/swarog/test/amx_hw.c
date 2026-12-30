// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The software tiles against a real processor with AMX, in one program: the test programs amx_tiles.c and
// amx_fault.c are linked into it several times, built natively and lowered (test/amx-hardware.sh). No plugin is
// needed at run time. It also asks the processor the questions that the manual leaves open and that the kernels
// for BF16 and FP16 will rest on (which NaN comes out), against a scalar model. SDE cannot settle that,
// so a difference of the model counts for the exit status only with AMX_HW_MODEL=1 (the dispatch workflow).
//
// Exit status: 0 equal, 1 different, 77 skipped (the reason is printed). AMX_HW_UNCHECKED=1 skips the question
// to /proc/cpuinfo and the fault cases: for runs under Intel SDE, which ends a program on an AMX fault.
#define _GNU_SOURCE
#include <cpuid.h>
#include <immintrin.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define VARIANTS(X) X(native) X(x86_64) X(haswell) X(avx512)
#define DECLARE(v) int tiles_##v(void); int fault_##v(int, char **); int fp_##v(void); int bits_##v(void);
VARIANTS(DECLARE)

static int differences;

static int has_flag(const char *flags, const char *name) {
  size_t n = strlen(name);
  for (const char *p = flags; (p = strstr(p, name)); p += n)
    if ((p == flags || p[-1] == ' ' || p[-1] == ':') && (p[n] == ' ' || p[n] == '\n' || !p[n]))
      return 1;
  return 0;
}
static char flags[16384];
static void read_flags(void) {
  FILE *f = fopen("/proc/cpuinfo", "r");
  while (f && fgets(flags, sizeof flags, f))
    if (!strncmp(flags, "flags", 5))
      break;
  if (f)
    fclose(f);
}

// AMX-FP16 is a feature bit that Linux does not list in /proc/cpuinfo: CPUID leaf 7, subleaf 1, EAX bit 21.
static int has_amx_fp16(void) {
  unsigned a = 0, b = 0, c = 0, d = 0;
  return __get_cpuid_count(7, 1, &a, &b, &c, &d) && (a >> 21 & 1);
}

// the output of one copy of a test program
static size_t capture(int (*test)(void), char *out, size_t size) {
  FILE *t = tmpfile();
  if (!t)
    exit(2);
  fflush(stdout);
  int saved = dup(1);
  dup2(fileno(t), 1);
  test();
  fflush(stdout);
  dup2(saved, 1);
  close(saved);
  fseek(t, 0, SEEK_SET);
  size_t n = fread(out, 1, size - 1, t);
  out[n] = 0;
  fclose(t);
  return n;
}

static void tiles(void) {
  static char want[8192], got[8192];
  capture(tiles_native, want, sizeof want);
  struct { const char *name; int (*test)(void); int usable; } soft[] = {
      {"x86-64", tiles_x86_64, 1}, {"haswell", tiles_haswell, has_flag(flags, "avx2")},
      {"skylake-avx512", tiles_avx512, has_flag(flags, "avx512bw")}};
  for (int i = 0; i < 3; i++) {
    if (!soft[i].usable && !getenv("AMX_HW_UNCHECKED")) {
      printf("amx-hw tiles %s: skipped, the processor lacks its instructions\n", soft[i].name);
      continue;
    }
    capture(soft[i].test, got, sizeof got);
    int same = *want && !strcmp(want, got);
    printf("amx-hw tiles %s: %s\n", soft[i].name, same ? "equal to the processor" : "DIFFERENT");
    if (!same) {
      differences++;
      printf("processor:\n%ssoftware:\n%s", want, got);
    }
  }
}

// BF16 and FP16: the results with all NaNs alike, and their raw bits (which NaN). A difference in the bits alone
// fails only with AMX_HW_MODEL=1, as the model does (the kernels follow SDE there).
static void products(void) {
  static char want[2][8192], got[8192];
  int (*soft[2][3])(void) = {{fp_x86_64, fp_haswell, fp_avx512}, {bits_x86_64, bits_haswell, bits_avx512}};
  int (*native[2])(void) = {fp_native, bits_native};
  const char *name[3] = {"x86-64", "haswell", "skylake-avx512"};
  int usable[3] = {1, has_flag(flags, "avx2"), has_flag(flags, "avx512bw")};
  if (!getenv("AMX_HW_UNCHECKED") && !has_flag(flags, "amx_bf16")) {
    puts("amx-hw products bf16, fp16: skipped, no amx_bf16");
    return;
  }
  if (!has_amx_fp16())
    setenv("AMX_NOFP16", "1", 1);
  for (int bits = 0; bits < 2; bits++) {
    capture(native[bits], want[bits], sizeof want[bits]);
    for (int i = 0; i < 3; i++) {
      if (!usable[i] && !getenv("AMX_HW_UNCHECKED"))
        continue;
      capture(soft[bits][i], got, sizeof got);
      int same = *want[bits] && !strcmp(want[bits], got);
      printf("amx-hw %s %s: %s\n", bits ? "NaN bits" : "products", name[i], same ? "equal to the processor" : "DIFFERENT");
      if (!same) {
        printf("processor:\n%ssoftware:\n%s", want[bits], got);
        differences += !bits || getenv("AMX_HW_MODEL");
      }
    }
  }
}

// how one fault case ends, in a process of its own: 0 no fault, else the signal
static int fault_class(int (*test)(int, char **), int k) {
  fflush(stdout);
  pid_t p = fork();
  if (!p) {
    struct rlimit core = {1, 1};
    setrlimit(RLIMIT_CORE, &core);
    char number[8], *argv[] = {(char *)"fault", number, 0};
    snprintf(number, sizeof number, "%d", k);
    if (!freopen("/dev/null", "w", stdout))
      _exit(3);
    _exit(test(2, argv));
  }
  int status = 0;
  waitpid(p, &status, 0);
  return WIFSIGNALED(status) ? WTERMSIG(status) : WEXITSTATUS(status) ? -WEXITSTATUS(status) : 0;
}

static void faults(void) {
  int bad = 0, n = 0;
  for (int k = 0; k < 39; k++, n++) {
    int want = fault_class(fault_native, k), got = fault_class(fault_x86_64, k);
    if (want != got) {
      printf("amx-hw fault case %d: processor signal %d, software signal %d\n", k, want, got);
      bad++;
    }
  }
  printf("amx-hw faults: %d cases, %d different\n", n, bad);
  differences += bad != 0;
}

// ---- TDPBF16PS and TDPFP16PS against the scalar model (docs/stage6-amx.md, section on what is open) ----
// Per element two running sums from +0, one fused step per k, round to nearest, FTZ; BF16 inputs DAZ. A NaN is
// taken from A, then B, then the sum; the even sum before the odd one, the destination before both.
static uint32_t bits(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static float num(uint32_t u) { float f; memcpy(&f, &u, 4); return f; }
static int isnan32(uint32_t u) { return (u & 0x7fffffffu) > 0x7f800000u; }
static uint32_t daz(uint32_t u) { return (u & 0x7f800000u) ? u : u & 0x80000000u; }
static uint32_t from_half(uint16_t h) {
  uint32_t s = (uint32_t)(h >> 15) << 31, e = h >> 10 & 31, m = h & 1023;
  if (e == 31)
    return s | 0x7f800000u | m << 13;
  if (e)
    return s | (e + 112) << 23 | m << 13;
  float f = (float)m * 0x1p-24f;
  return s | bits(f);
}
// Which NaN comes out is not in the manual, so all 24 orders are tried: in the fused step the six orders of the
// operands (A, B, running sum), then the even or the odd sum first, then the destination first or last.
static const unsigned char ORDER[6][3] = {{0, 1, 2}, {0, 2, 1}, {1, 0, 2}, {1, 2, 0}, {2, 0, 1}, {2, 1, 0}};
static uint32_t step(uint32_t a, uint32_t b, uint32_t t, int order) {
  uint32_t v[3] = {a, b, t};
  for (int i = 0; i < 3; i++)
    if (isnan32(v[ORDER[order][i]]))
      return v[ORDER[order][i]] | 0x400000;
  volatile double d = (double)num(a) * (double)num(b) + (double)num(t);
  volatile float r = (float)d;
  return bits(r);
}
static uint32_t add(uint32_t x, uint32_t y) {
  if (isnan32(x)) return x | 0x400000;
  if (isnan32(y)) return y | 0x400000;
  volatile float a = num(x), b = num(y), r;
  r = a + b;
  return bits(r);
}
static uint64_t seed = 0x2545F4914F6CDD1Dull;
static uint32_t rnd(void) {
  seed = seed * 6364136223846793005ull + 1442695040888963407ull;
  return (uint32_t)(seed >> 30);
}
static uint16_t element(int fp16, int kind) {
  uint16_t x = (uint16_t)rnd();
  if (kind && !(rnd() % 12))
    x = (x & (fp16 ? 0x83ff : 0x807f)) | (fp16 ? 0x7c00 : 0x7f80) | (rnd() & 1); // NaN and Inf
  if (kind == 2 && rnd() % 3 == 0)
    x &= fp16 ? 0x83ff : 0x807f; // zeros and denormals
  return x;
}

__attribute__((target("amx-tile,amx-bf16"), noinline)) static void hw_bf16(uint32_t *c, const uint16_t *a, const uint16_t *b) {
  _tile_loadd(0, c, 64); _tile_loadd(1, a, 64); _tile_loadd(2, b, 64);
  _tile_dpbf16ps(0, 1, 2);
  _tile_stored(0, c, 64);
}
__attribute__((target("amx-tile,amx-fp16"), noinline)) static void hw_fp16(uint32_t *c, const uint16_t *a, const uint16_t *b) {
  _tile_loadd(0, c, 64); _tile_loadd(1, a, 64); _tile_loadd(2, b, 64);
  _tile_dpfp16ps(0, 1, 2);
  _tile_stored(0, c, 64);
}
enum { RULE = 0 }; // operands A, B, sum; even sum first; destination first
__attribute__((target("amx-tile"))) static void model_check(int fp16) {
  static uint8_t cfg[64] __attribute__((aligned(64)));
  static uint16_t a[512], b[512];
  static uint32_t c[256], got[256];
  cfg[0] = 1;
  for (int t = 0; t < 3; t++) cfg[16 + 2 * t] = 64, cfg[48 + t] = 16;
  _tile_loadconfig(cfg);
  long bad[24] = {0}, arithmetic = 0, n = 0;
  int shown = 0;
  for (int it = 0; it < 200; it++) {
    for (int i = 0; i < 512; i++) a[i] = element(fp16, it % 3), b[i] = element(fp16, it % 3);
    for (int i = 0; i < 256; i++) {
      uint32_t r = rnd();
      c[i] = it % 3 && !(rnd() % 8) ? 0x7f800000u | (r & 0x807fffffu) : !(rnd() % 6) ? r & 0x807fffffu : r;
    }
    memcpy(got, c, sizeof c);
    if (fp16) hw_fp16(got, a, b); else hw_bf16(got, a, b);
    unsigned old = _mm_getcsr();
    _mm_setcsr(0x9fc0);
    for (int m = 0; m < 16; m++)
      for (int col = 0; col < 16; col++, n++) {
        uint32_t e[6] = {0}, o[6] = {0};
        for (int k = 0; k < 16; k++) {
          uint16_t ae = a[32 * m + 2 * k], ao = a[32 * m + 2 * k + 1], be = b[32 * k + 2 * col], bo = b[32 * k + 2 * col + 1];
          uint32_t x = fp16 ? from_half(ae) : daz((uint32_t)ae << 16), y = fp16 ? from_half(be) : daz((uint32_t)be << 16);
          uint32_t z = fp16 ? from_half(ao) : daz((uint32_t)ao << 16), w = fp16 ? from_half(bo) : daz((uint32_t)bo << 16);
          for (int p = 0; p < 6; p++)
            e[p] = step(x, y, e[p], p), o[p] = step(z, w, o[p], p);
        }
        uint32_t hw = got[16 * m + col], dst = daz(c[16 * m + col]);
        for (int q = 0; q < 24; q++) {
          int p = q / 4;
          uint32_t pair = q & 1 ? add(o[p], e[p]) : add(e[p], o[p]);
          uint32_t want = q & 2 ? add(pair, dst) : add(dst, pair);
          bad[q] += want != hw;
          if (q == RULE && want != hw) {
            arithmetic += !(isnan32(want) && isnan32(hw));
            if (shown++ < 4)
              printf("amx-hw %s difference: c %08x even %08x odd %08x processor %08x model %08x\n", fp16 ? "fp16" : "bf16",
                     c[16 * m + col], e[p], o[p], hw, want);
          }
        }
      }
    _mm_setcsr(old);
  }
  _tile_release();
  const char *name = fp16 ? "tdpfp16ps" : "tdpbf16ps";
  printf("amx-hw %s model (NaN order): %ld of %ld elements differ, %ld of them not between two NaNs\n", name, bad[RULE], n,
         arithmetic);
  if (bad[RULE]) // the whole table, to find the rule this processor follows
    for (int q = 0; q < 24; q++)
      printf("amx-hw %s order %c%c%c, %s sum first, destination %s: %ld differ\n", name, "ABS"[ORDER[q / 4][0]],
             "ABS"[ORDER[q / 4][1]], "ABS"[ORDER[q / 4][2]], q & 1 ? "odd" : "even", q & 2 ? "last" : "first", bad[q]);
  if (getenv("AMX_HW_MODEL"))
    differences += bad[RULE] != 0;
}

// The one place where SDE and the manual disagree: a negative denormal destination and sums of +0. The manual
// gives the last addition DAZ, so the result is +0. SDE 10.17 on an Intel host without FMA returns -0 for
// TDPFP16PS. Reported on its own; it fails the run only with AMX_HW_MODEL=1.
__attribute__((target("amx-tile"))) static void denormal_destination(int fp16) {
  static uint8_t cfg[64] __attribute__((aligned(64)));
  static uint16_t zero[512];
  static uint32_t c[256], got[256];
  cfg[0] = 1;
  for (int t = 0; t < 3; t++) cfg[16 + 2 * t] = 64, cfg[48 + t] = 16;
  _tile_loadconfig(cfg);
  for (int i = 0; i < 256; i++)
    c[i] = i & 1 ? 0x80000001u : 0x802c8d96u;
  memcpy(got, c, sizeof c);
  if (fp16) hw_fp16(got, zero, zero); else hw_bf16(got, zero, zero);
  _tile_release();
  int bad = 0;
  for (int i = 0; i < 256; i++)
    bad += got[i] != 0;
  printf("amx-hw %s negative denormal destination: %s (%08x %08x)\n", fp16 ? "tdpfp16ps" : "tdpbf16ps",
         bad ? "NOT +0, against the manual" : "+0, as the manual", got[0], got[1]);
  if (getenv("AMX_HW_MODEL"))
    differences += bad != 0;
}

int main(void) {
  setvbuf(stdout, 0, _IOLBF, 0);
  int unchecked = getenv("AMX_HW_UNCHECKED") != 0;
  read_flags();
  if (!unchecked && (!has_flag(flags, "amx_tile") || !has_flag(flags, "amx_int8"))) {
    puts("amx-hw SKIP: this processor has no amx_tile and amx_int8 (/proc/cpuinfo)");
    return 77;
  }
  // Linux gives tile data only to a process that asks: ARCH_REQ_XCOMP_PERM, XTILEDATA
  if (syscall(SYS_arch_prctl, 0x1023, 18)) {
    puts("amx-hw SKIP: the kernel refuses tile data (arch_prctl ARCH_REQ_XCOMP_PERM)");
    return 77;
  }
  tiles();
  products();
  if (!unchecked)
    faults();
  if (unchecked || has_flag(flags, "amx_bf16"))
    model_check(0), denormal_destination(0);
  else
    puts("amx-hw tdpbf16ps model: skipped, no amx_bf16");
  if (has_amx_fp16())
    model_check(1), denormal_destination(1);
  else
    puts("amx-hw tdpfp16ps model: skipped, no amx_fp16");
  printf("amx-hw: %s\n", differences ? "DIFFERENT" : "all equal");
  return differences != 0;
}
