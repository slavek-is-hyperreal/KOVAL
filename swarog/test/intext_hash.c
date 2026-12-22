// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SHA-512, SM3 and SM4 (128 and 256 bits), every SM3 round immediate and all 256 inputs of the
// SM4 S-box. The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

NI static __m256i m1(__m256i a, __m128i b) { return _mm256_sha512msg1_epi64(a, b); }
NI static __m256i m2(__m256i a, __m256i b) { return _mm256_sha512msg2_epi64(a, b); }
NI static __m256i r2(__m256i a, __m256i b, __m128i k) { return _mm256_sha512rnds2_epi64(a, b, k); }
NI static __m128i s1(__m128i a, __m128i b, __m128i c) { return _mm_sm3msg1_epi32(a, b, c); }
NI static __m128i s2(__m128i a, __m128i b, __m128i c) { return _mm_sm3msg2_epi32(a, b, c); }
NI static __m128i k128(__m128i a, __m128i b) { return _mm_sm4key4_epi32(a, b); }
NI static __m128i e128(__m128i a, __m128i b) { return _mm_sm4rnds4_epi32(a, b); }
NI static __m256i k256(__m256i a, __m256i b) { return _mm256_sm4key4_epi32(a, b); }
NI static __m256i e256(__m256i a, __m256i b) { return _mm256_sm4rnds4_epi32(a, b); }
#define BYTES16(X, v) X(v##0) X(v##1) X(v##2) X(v##3) X(v##4) X(v##5) X(v##6) X(v##7) X(v##8) X(v##9) X(v##a) X(v##b) X(v##c) X(v##d) X(v##e) X(v##f)
#define BYTES(X) BYTES16(X, 0x0) BYTES16(X, 0x1) BYTES16(X, 0x2) BYTES16(X, 0x3) BYTES16(X, 0x4) BYTES16(X, 0x5) BYTES16(X, 0x6) BYTES16(X, 0x7) \
  BYTES16(X, 0x8) BYTES16(X, 0x9) BYTES16(X, 0xa) BYTES16(X, 0xb) BYTES16(X, 0xc) BYTES16(X, 0xd) BYTES16(X, 0xe) BYTES16(X, 0xf)
NI static void sm3_all_rounds(__m128i a, __m128i b, __m128i c, uint64_t *h) {
#define C(I) HASH(*h, _mm_sm3rnds2_epi32(a, b, c, I));
  BYTES(C)
#undef C
}

int main(void) {
  uint64_t h[9];
  for (int j = 0; j < 9; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    __m256i a = LD256(x, 0), b = LD256(y, 0);
    __m128i p = LD128(x, 0), q = LD128(y, 0), r = LD128(z, 0);
    HASH(h[0], m1(a, r)); HASH(h[1], m2(a, b)); HASH(h[2], r2(a, b, r));
    HASH(h[3], s1(p, q, r)); HASH(h[4], s2(p, q, r));
    HASH(h[5], k128(p, q)); HASH(h[6], e128(p, q));
    HASH(h[7], k256(a, b)); HASH(h[8], e256(a, b));
  }
  put("sha512msg1", h[0]); put("sha512msg2", h[1]); put("sha512rnds2", h[2]);
  put("sm3msg1", h[3]); put("sm3msg2", h[4]);
  put("sm4key4", h[5]); put("sm4rnds4", h[6]); put("sm4key4_256", h[7]); put("sm4rnds4_256", h[8]);
  uint64_t hr = H0;
  for (int i = 0; i < 64; i++) {
    V512 x = gen(), y = gen(), z = gen();
    sm3_all_rounds(LD128(x, 0), LD128(y, 0), LD128(z, 0), &hr);
  }
  put("sm3rnds2_all_imm", hr);
  // the S-box on every byte value: state zero, round key word = the byte four times
  uint64_t hs = H0;
  for (int v = 0; v < 256; v++)
    HASH(hs, e128(_mm_setzero_si128(), _mm_set_epi32(v, v, v, (int)(v * 0x01010101u))));
  put("sm4_sbox_all", hs);
  return 0;
}
