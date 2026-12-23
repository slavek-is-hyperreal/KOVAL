// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Shared helpers of the stage 2+ equivalence tests (SSE4.1 / SSE4.2). Each
// test prints "<name> <fnv1a hash of all results>"; run-tests.sh compares the
// lines of the native oracle (SDE -nhm) with those of every lowered rung.
#ifndef SWAROG_EQUIV_COMMON_H
#define SWAROG_EQUIV_COMMON_H
#ifdef SWAROG_NOLIBC
typedef unsigned long long uint64_t;
typedef unsigned int uint32_t;
typedef unsigned short uint16_t;
typedef unsigned char uint8_t;
typedef signed char int8_t;
typedef short int16_t;
typedef int int32_t;
typedef long long int64_t;
int printf(const char *, ...);
#define memset __builtin_memset
#define memcpy __builtin_memcpy
#else
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#endif
#include <immintrin.h>

static uint64_t rng_state = 0x9E3779B97F4A7C15ull;
static uint64_t rnd(void) {
  uint64_t x = rng_state;
  x ^= x >> 12;
  x ^= x << 25;
  x ^= x >> 27;
  rng_state = x;
  return x * 0x2545F4914F6CDD1Dull;
}
static uint64_t fnv_byte(uint64_t h, uint8_t b) {
  h ^= b;
  return h * 0x100000001B3ull;
}
static uint64_t fnv_u64(uint64_t h, uint64_t v) {
  for (int i = 0; i < 8; i++)
    h = fnv_byte(h, (uint8_t)(v >> (8 * i)));
  return h;
}
static uint64_t fnv_m128(uint64_t h, __m128i v) {
  uint8_t b[16];
  _mm_storeu_si128((__m128i *)b, v);
  for (int i = 0; i < 16; i++)
    h = fnv_byte(h, b[i]);
  return h;
}
#endif
