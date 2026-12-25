// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 2: CRC32C (SSE4.2 crc32 instruction) equivalence. Build with
// -msse4.2 at the front end. The native instruction (SDE -nhm) is the oracle.
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 100000
#endif

static const uint64_t edge64[] = {0x0ull, 0xFFFFFFFFFFFFFFFFull, 0x1ull, 0x80ull,
                                  0xFFull, 0x8000ull, 0xFFFFull, 0x80000000ull,
                                  0xFFFFFFFFull, 0x8000000000000000ull,
                                  0x00000000FFFFFFFFull, 0xFFFFFFFF00000000ull,
                                  0x82F63B78ull, 0x0123456789ABCDEFull};
#define NE (sizeof edge64 / sizeof edge64[0])
static uint64_t gen(void) {
  uint64_t r = rnd();
  return (r & 3) == 0 ? edge64[(r >> 8) % NE] : rnd();
}

// 64-bit operand form: on i386 (no crc32q) two 32-bit steps give the same value.
static uint64_t crc64(uint64_t c, uint64_t v) {
#ifdef __x86_64__
  return _mm_crc32_u64(c, v);
#else
  return _mm_crc32_u32(_mm_crc32_u32((uint32_t)c, (uint32_t)v), (uint32_t)(v >> 32));
#endif
}

static uint32_t crc_buf(const uint8_t *p, unsigned n) { // classic iSCSI usage
  uint32_t c = 0xFFFFFFFFu;
  for (unsigned i = 0; i < n; i++)
    c = _mm_crc32_u8(c, p[i]);
  return c ^ 0xFFFFFFFFu;
}
static uint32_t crc_buf_wide(const uint8_t *p, unsigned n) { // 8/4/2/1 byte steps
  uint32_t c = 0xFFFFFFFFu;
  unsigned i = 0;
  for (; i + 8 <= n; i += 8) {
    uint64_t v;
    memcpy(&v, p + i, 8);
    c = (uint32_t)crc64(c, v);
  }
  for (; i + 4 <= n; i += 4) {
    uint32_t v;
    memcpy(&v, p + i, 4);
    c = _mm_crc32_u32(c, v);
  }
  for (; i + 2 <= n; i += 2) {
    uint16_t v;
    memcpy(&v, p + i, 2);
    c = _mm_crc32_u16(c, v);
  }
  for (; i < n; i++)
    c = _mm_crc32_u8(c, p[i]);
  return c ^ 0xFFFFFFFFu;
}

int main(void) {
  uint64_t h;
  // --- raw instruction, every width, random + edge operands
  rng_state = 0x1111;
  h = 0xCBF29CE484222325ull;
  for (int i = 0; i < ITERS; i++)
    h = fnv_u64(h, _mm_crc32_u8((uint32_t)gen(), (uint8_t)gen()));
  printf("crc32_u8 %016llx\n", (unsigned long long)h);
  rng_state = 0x2222;
  h = 0xCBF29CE484222325ull;
  for (int i = 0; i < ITERS; i++)
    h = fnv_u64(h, _mm_crc32_u16((uint32_t)gen(), (uint16_t)gen()));
  printf("crc32_u16 %016llx\n", (unsigned long long)h);
  rng_state = 0x3333;
  h = 0xCBF29CE484222325ull;
  for (int i = 0; i < ITERS; i++)
    h = fnv_u64(h, _mm_crc32_u32((uint32_t)gen(), (uint32_t)gen()));
  printf("crc32_u32 %016llx\n", (unsigned long long)h);
  rng_state = 0x4444;
  h = 0xCBF29CE484222325ull;
  for (int i = 0; i < ITERS; i++) {
    uint64_t c = gen(), v = gen();
    h = fnv_u64(h, crc64(c, v)); // 64-bit crc operand, result < 2^32 (crc32q)
  }
  printf("crc32_u64 %016llx\n", (unsigned long long)h);
  // --- edge cross product (all widths)
  h = 0xCBF29CE484222325ull;
  for (unsigned i = 0; i < NE; i++)
    for (unsigned j = 0; j < NE; j++) {
      h = fnv_u64(h, _mm_crc32_u8((uint32_t)edge64[i], (uint8_t)edge64[j]));
      h = fnv_u64(h, _mm_crc32_u16((uint32_t)edge64[i], (uint16_t)edge64[j]));
      h = fnv_u64(h, _mm_crc32_u32((uint32_t)edge64[i], (uint32_t)edge64[j]));
      h = fnv_u64(h, crc64(edge64[i], edge64[j]));
    }
  printf("crc32_edges %016llx\n", (unsigned long long)h);
  // --- every byte value as data, from several seeds
  h = 0xCBF29CE484222325ull;
  for (unsigned b = 0; b < 256; b++)
    for (unsigned s = 0; s < 8; s++)
      h = fnv_u64(h, _mm_crc32_u8(s ? (uint32_t)(s * 0x9E3779B9u) : 0u, (uint8_t)b));
  printf("crc32_bytes %016llx\n", (unsigned long long)h);
  // --- buffers: byte-wise and wide steps must agree (and match the oracle)
  static uint8_t buf[4096];
  rng_state = 0x5555;
  h = 0xCBF29CE484222325ull;
  uint64_t hw = 0xCBF29CE484222325ull;
  int agree = 1;
  for (int it = 0; it < 2000; it++) {
    unsigned n = (unsigned)(rnd() % 1500);
    for (unsigned i = 0; i < n; i++)
      buf[i] = (uint8_t)rnd();
    uint32_t a = crc_buf(buf, n), b = crc_buf_wide(buf, n);
    agree &= a == b;
    h = fnv_u64(h, a);
    hw = fnv_u64(hw, b);
  }
  printf("crc32_buffers %016llx\n", (unsigned long long)h);
  printf("crc32_buffers_wide %016llx\n", (unsigned long long)hw);
  printf("crc32_wide_agrees %016llx\n", (unsigned long long)agree);
  // --- published CRC-32C (Castagnoli) check values (iSCSI, RFC 3720 B.4)
  {
    static const char s[] = "123456789";
    printf("crc32c_123456789 %016llx\n", (unsigned long long)crc_buf((const uint8_t *)s, 9));
    uint8_t z[32], f[32], up[32], dn[32];
    for (int i = 0; i < 32; i++) {
      z[i] = 0;
      f[i] = 0xFF;
      up[i] = (uint8_t)i;
      dn[i] = (uint8_t)(31 - i);
    }
    printf("crc32c_zero32 %016llx\n", (unsigned long long)crc_buf(z, 32));    // 8a9136aa
    printf("crc32c_ones32 %016llx\n", (unsigned long long)crc_buf(f, 32));    // 62a8ab43
    printf("crc32c_up32 %016llx\n", (unsigned long long)crc_buf(up, 32));     // 46dd794e
    printf("crc32c_down32 %016llx\n", (unsigned long long)crc_buf(dn, 32));   // 113fdb5c
    printf("crc32c_empty %016llx\n", (unsigned long long)crc_buf(z, 0));      // 0
  }
  return 0;
}
