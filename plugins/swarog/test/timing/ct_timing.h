// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// A statistical timing test of code that must run in constant time, after the method of
// O. Reparaz, J. Balasch and I. Verbauwhede, "Dude, is my code constant time?" (DATE 2017):
// two classes of inputs (one fixed value, or fresh random values) are measured in random
// order, the slowest measurements are cut off at several percentiles, and Welch's t-test
// compares the two classes. |t| > 10 means the time depends on the input.
//
// It can show a leak, never its absence: "no difference found" holds for this processor,
// these inputs and this number of samples only. Run it on a quiet machine, not in CI.
//
// A test program describes its targets and calls ct_timing_main. Every program must have a
// deliberately leaky control target: when the control is not detected, the run says nothing.
#ifndef SWAROG_CT_TIMING_H
#define SWAROG_CT_TIMING_H
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <x86intrin.h>

#define CT_MAX_INPUT 256
#define CT_THRESHOLD 10.0

struct ct_target {
  const char *name;
  size_t data_len, key_len; // at most CT_MAX_INPUT each
  void (*run)(const uint8_t *data, const uint8_t *key, uint8_t *out);
  void (*before)(void); // before each measurement, outside of the timed part; may be NULL
  int control;          // deliberately leaky: must be detected
};

static uint64_t ct_state = 0x9e3779b97f4a7c15ull;
static uint64_t ct_rand(void) {
  ct_state ^= ct_state << 13;
  ct_state ^= ct_state >> 7;
  ct_state ^= ct_state << 17;
  return ct_state;
}
static void ct_fill(uint8_t *p, size_t n) {
  for (size_t i = 0; i < n; i += 8) {
    uint64_t r = ct_rand();
    memcpy(p + i, &r, n - i < 8 ? n - i : 8);
  }
}

static inline uint64_t ct_start(void) {
  _mm_lfence();
  uint64_t t = __rdtsc();
  _mm_lfence();
  return t;
}
static inline uint64_t ct_stop(void) {
  _mm_lfence();
  uint64_t t = __rdtsc();
  _mm_lfence();
  return t;
}

static int ct_cmp(const void *a, const void *b) {
  uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
  return x < y ? -1 : x > y;
}

// Welch's t of the two classes, over the measurements at or below the limit.
static double ct_welch(const uint64_t *t, const uint8_t *cls, size_t n, uint64_t limit) {
  double mean[2] = {0, 0}, m2[2] = {0, 0}, cnt[2] = {0, 0};
  for (size_t i = 0; i < n; i++) {
    if (t[i] > limit) continue;
    int c = cls[i];
    double d = (double)t[i] - mean[c];
    cnt[c] += 1;
    mean[c] += d / cnt[c];
    m2[c] += d * ((double)t[i] - mean[c]);
  }
  if (cnt[0] < 100 || cnt[1] < 100) return 0;
  double v = m2[0] / (cnt[0] - 1) / cnt[0] + m2[1] / (cnt[1] - 1) / cnt[1];
  return v > 0 ? (mean[0] - mean[1]) / sqrt(v) : (mean[0] == mean[1] ? 0 : 1e9);
}

// One repetition: the largest |t| over the cuts. secret_is_key: the key is fixed or random
// and the data is random; else the data is fixed or random and the key stays one value.
static double ct_once(const struct ct_target *g, int secret_is_key, int rep, size_t n, uint64_t *t, uint8_t *cls) {
  uint8_t fixed[CT_MAX_INPUT], other[CT_MAX_INPUT], fresh[CT_MAX_INPUT], secret[CT_MAX_INPUT], out[2 * CT_MAX_INPUT];
  size_t len = secret_is_key ? g->key_len : g->data_len, olen = secret_is_key ? g->data_len : g->key_len;
  memset(fixed, 0, sizeof fixed); // the first repetition: all zero; later: one random value each
  if (rep) ct_fill(fixed, len);
  ct_fill(other, olen);
  for (size_t i = 0; i < n + n / 100; i++) {
    int c = (int)(ct_rand() >> 40) & 1;
    ct_fill(fresh, len);
    uint8_t mask = (uint8_t)-c; // both classes prepare their input with the same instructions
    for (size_t j = 0; j < len; j++) secret[j] = (uint8_t)((fresh[j] & mask) | (fixed[j] & ~mask));
    if (secret_is_key) ct_fill(other, olen);
    if (g->before) g->before();
    const uint8_t *data = secret_is_key ? other : secret, *key = secret_is_key ? secret : other;
    uint64_t a = ct_start();
    g->run(data, key, out);
    uint64_t b = ct_stop();
    __asm__ volatile("" : : "r"(out) : "memory");
    if (i < n / 100) continue; // warm up
    t[i - n / 100] = b - a;
    cls[i - n / 100] = (uint8_t)c;
  }
  uint64_t *s = malloc(n * sizeof *s);
  memcpy(s, t, n * sizeof *s);
  qsort(s, n, sizeof *s, ct_cmp);
  static const double cut[] = {0.50, 0.75, 0.90, 0.99, 0.999, 1.0};
  double worst = 0;
  for (unsigned k = 0; k < sizeof cut / sizeof *cut; k++) {
    double v = fabs(ct_welch(t, cls, n, s[(size_t)(cut[k] * (double)(n - 1))]));
    if (v > worst) worst = v;
  }
  free(s);
  return worst;
}

// Arguments: samples per repetition (default 1000000), repetitions (default 5). A leak needs
// |t| > 10 in most repetitions, so that one noisy run does not decide. Exit 0: every control
// detected and no difference in the other targets; 1: a difference; 2: inconclusive.
static int ct_timing_main(int argc, char **argv, const struct ct_target *g, unsigned targets) {
  size_t n = argc > 1 ? strtoull(argv[1], 0, 0) : 1000000;
  int reps = argc > 2 ? atoi(argv[2]) : 5, leak = 0, blind = 0;
  uint64_t *t = malloc(n * sizeof *t);
  uint8_t *cls = malloc(n);
  printf("samples per repetition %zu, repetitions %d, threshold |t| > %.0f\n", n, reps, CT_THRESHOLD);
  for (unsigned i = 0; i < targets; i++)
    for (int key = 0; key < 2; key++) {
      int over = 0;
      double worst = 0;
      printf("  %-28s fixed/random %-4s |t| =", g[i].name, key ? "key" : "data");
      for (int r = 0; r < reps; r++) {
        double v = ct_once(&g[i], key, r, n, t, cls);
        printf(" %.1f", v);
        fflush(stdout);
        over += v > CT_THRESHOLD;
        if (v > worst) worst = v;
      }
      int found = 2 * over > reps;
      printf("  -> %s\n", found ? (g[i].control ? "DETECTED (control, expected)" : "DIFFERENCE FOUND")
                                : (g[i].control ? "CONTROL NOT DETECTED" : "no difference found (not a proof)"));
      if (g[i].control) blind |= !found;
      else leak |= found;
    }
  printf("%s\n", blind ? "INCONCLUSIVE: a leaky control was not detected"
                 : leak ? "RESULT: the time depends on the input"
                        : "RESULT: no difference found; this is not a proof of constant time");
  return blind ? 2 : leak;
}
#endif
