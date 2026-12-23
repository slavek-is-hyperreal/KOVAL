// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Every encoding of the packed FP16 fused multiply-add on zmm: a hash of the results, once without and once with NaN operands.
#include <immintrin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
static uint64_t s; static uint64_t rnd(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
typedef union { uint16_t u[32]; __m512h z; } H;
typedef void (*F)(H *, const H *, const H *);
static void fmadd132r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd132ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmadd132m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd132ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fmadd213r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd213ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmadd213m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd213ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fmadd231r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd231ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmadd231m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmadd231ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fmsub132r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub132ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmsub132m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub132ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fmsub213r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub213ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmsub213m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub213ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fmsub231r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub231ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fmsub231m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfmsub231ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmadd132r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd132ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmadd132m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd132ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmadd213r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd213ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmadd213m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd213ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmadd231r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd231ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmadd231m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmadd231ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmsub132r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub132ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmsub132m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub132ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmsub213r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub213ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmsub213m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub213ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static void fnmsub231r(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub231ph %2, %1, %0" : "+v"(x) : "v"(y), "v"(w)); (void)w; d->z = x; }
static void fnmsub231m(H *d, const H *b, const H *c) { register __m512h x __asm__("zmm0") = d->z, y __asm__("zmm1") = b->z, w __asm__("zmm2") = c->z; __asm__("vfnmsub231ph %2, %1, %0" : "+v"(x) : "v"(y), "m"(c->z)); (void)w; d->z = x; }
static const struct { const char *n; F f; } T[] = {{"fmadd132r", fmadd132r}, {"fmadd132m", fmadd132m}, {"fmadd213r", fmadd213r}, {"fmadd213m", fmadd213m}, {"fmadd231r", fmadd231r}, {"fmadd231m", fmadd231m}, {"fmsub132r", fmsub132r}, {"fmsub132m", fmsub132m}, {"fmsub213r", fmsub213r}, {"fmsub213m", fmsub213m}, {"fmsub231r", fmsub231r}, {"fmsub231m", fmsub231m}, {"fnmadd132r", fnmadd132r}, {"fnmadd132m", fnmadd132m}, {"fnmadd213r", fnmadd213r}, {"fnmadd213m", fnmadd213m}, {"fnmadd231r", fnmadd231r}, {"fnmadd231m", fnmadd231m}, {"fnmsub132r", fnmsub132r}, {"fnmsub132m", fnmsub132m}, {"fnmsub213r", fnmsub213r}, {"fnmsub213m", fnmsub213m}, {"fnmsub231r", fnmsub231r}, {"fnmsub231m", fnmsub231m}};
int main(void) {
  unsigned cw[] = {0x1F80, 0x9FC0};
  for (unsigned k = 0; k < sizeof T / sizeof *T; k++) {
    printf("%-12s", T[k].n);
    for (int nan = 0; nan < 2; nan++) for (int m = 0; m < 2; m++) {
      uint64_t h = 0xcbf29ce484222325ull; s = 0x9E3779B97F4A7C15ull;
      for (int it = 0; it < 20000; it++) {
        H v[3];
        for (int j = 0; j < 3; j++) for (int i = 0; i < 32; i++) {
          uint16_t x = (uint16_t)rnd();
          if (nan) { if (rnd() & 1) x |= 0x7C01; } else if ((x & 0x7FFF) > 0x7C00) x ^= 0x4000;
          v[j].u[i] = x;
        }
        _mm_setcsr(cw[m]); T[k].f(&v[0], &v[1], &v[2]); _mm_setcsr(0x1F80);
        for (int i = 0; i < 32; i++) h = (h ^ v[0].u[i]) * 0x100000001b3ull;
      }
      printf(" %016llx", (unsigned long long)h);
    }
    printf("\n");
  }
  return 0;
}
