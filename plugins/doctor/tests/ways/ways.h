// What the programs in this directory share. Each is built twice: as it is,
// when every AVX2 instruction runs only after the test, and with TWIN, when
// three arguments lead to one without it. See ../ways.rs.
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <cpuid.h>
#include <immintrin.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef __cplusplus
#define NAMED extern "C"
#else
#define NAMED
#endif
#define NI __attribute__((noinline))
#define KEEP __attribute__((used, noinline))
#define BRANCH __asm__ volatile("")
#define STR_(x) #x
#define STR(x) STR_(x)
// A function in assembly, with its type and its size, and nothing beside it.
#define CODE(name, body) \
  __asm__(".text\n.balign 16,0xcc\n.type " #name ",@function\n" #name ": " body "\n.size " #name ",.-" #name "\n.fill 80,1,0xcc\n")
#ifdef TWIN
#define PICK(sound, twin) twin
#else
#define PICK(sound, twin) sound
#endif

typedef void fn(int *);

#ifndef MAIN
#ifndef OWN_AVX2
NAMED KEEP __attribute__((target("avx2"))) void avx2(int *);
NAMED KEEP __attribute__((visibility("hidden"), target("avx2"))) void avx2(int *a) {
  __m256i v = _mm256_loadu_si256((const __m256i *)a);
  _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
#endif
NAMED KEEP __attribute__((visibility("hidden"))) void base(int *a) {
  for (int i = 0; i < 8; i++) a[i] += a[i];
}
NAMED NI __attribute__((visibility("hidden"))) int has_avx2(void) {
  unsigned a, b, c, d;
  __cpuid(1, a, b, c, d);
  if ((c & (3u << 27)) != (3u << 27)) return 0;
  __asm__ volatile("xgetbv" : "=a"(a), "=d"(d) : "c"(0));
  if ((a & 6) != 6) return 0;
  __cpuid_count(7, 0, a, b, c, d);
  return (b >> 5) & 1;
}
#endif

#ifndef OWN_HAVE
#ifdef __cplusplus
extern "C" {
#endif
// Not where the data ends: the start-up code compares that address.
__attribute__((visibility("hidden"), aligned(64))) int have;
#ifdef __cplusplus
}
#endif
#endif

#ifndef OWN_MAIN
NAMED NI void way(int *a, int on);
#ifdef __cplusplus
extern "C"
#endif
int main(int argc, char **argv) {
  int a[8];
  for (int i = 0; i < 8; i++) a[i] = i + argc;
  have = has_avx2();
  way(a, argc > 3);
  if (have) {
    BRANCH;
    avx2(a);
  } else {
    base(a);
  }
  printf("%d\n", a[3]);
  return 0;
}
#endif
