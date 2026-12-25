// SPDX-License-Identifier: MIT
// Generic C that clang compiles to feature-specific instructions when the
// features are enabled: popcnt, lzcnt/tzcnt, andn, shlx/rorx, movbe, pmulld,
// ymm vector loops, AES/CLMUL need intrinsics (not used here).
#include <stdint.h>
uint32_t f_popcnt(uint32_t x) { return __builtin_popcount(x); }
uint32_t f_lzcnt(uint32_t x) { return x ? __builtin_clz(x) : 32; }
uint32_t f_tzcnt(uint32_t x) { return x ? __builtin_ctz(x) : 32; }
uint32_t f_andn(uint32_t a, uint32_t b) { return a & ~b; }
uint32_t f_shl(uint32_t a, uint32_t n) { return a << (n & 31); }
uint64_t f_rorx(uint64_t a) { return (a >> 13) | (a << 51); }
uint32_t f_bswap_load(const uint8_t *p) { uint32_t v; __builtin_memcpy(&v, p, 4); return __builtin_bswap32(v); }
void f_mul(int32_t *restrict d, const int32_t *restrict a, const int32_t *restrict b, int n) {
  for (int i = 0; i < n; i++) d[i] = a[i] * b[i];
}
void f_blend(int32_t *restrict d, const int32_t *restrict a, const int32_t *restrict b, int n) {
  for (int i = 0; i < n; i++) d[i] = (a[i] > b[i]) ? a[i] : b[i];
}
float f_dot(const float *a, const float *b, int n) {
  float s = 0; for (int i = 0; i < n; i++) s += a[i] * b[i]; return s;
}
