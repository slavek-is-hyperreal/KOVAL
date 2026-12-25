// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 4: AES-NI, PCLMULQDQ, SHA-NI (and VAES / VPCLMULQDQ) equivalence.
// One source, selected by -DCR_AES / -DCR_PCLMUL / -DCR_SHA / -DCR_VAES /
// -DCR_VPCLMUL (the front-end -m flags must match). The native instruction on an
// SDE chip is the oracle; every lowered rung must print the same hash on every
// line. Besides the random lines (ITERS = 100000 each) there are known-answer
// lines that print 1 when a published vector is reproduced:
//   AES   FIPS-197 appendix C.1-C.3 (AES-128/192/256 encrypt and decrypt, the key
//         schedule is expanded with aeskeygenassist), S-box for all 256 inputs
//   SHA   NIST SHA-1 / SHA-256 examples: "abc", "" and the 448-bit message
//   CLMUL small products and the GCM spec test case 2 (GHASH + tag)
#include "equiv_common.h"

#ifndef ITERS
#define ITERS 100000
#endif

static __m128i rnd128(void) {
  uint64_t a = rnd(), b = rnd();
  switch (rnd() & 31) { // some edge patterns
  case 0: return _mm_setzero_si128();
  case 1: return _mm_set1_epi32(-1);
  case 2: return _mm_set_epi64x((long long)a, 0);
  case 3: return _mm_set_epi64x(0, (long long)b);
  default: return _mm_set_epi64x((long long)a, (long long)b);
  }
}
static void put(const char *n, uint64_t h) { printf("%s %016llx\n", n, (unsigned long long)h); }
static int eqhex(const uint8_t *b, const char *hex, int n) {
  for (int i = 0; i < n; i++) {
    int hi = hex[2 * i] <= '9' ? hex[2 * i] - '0' : hex[2 * i] - 'a' + 10;
    int lo = hex[2 * i + 1] <= '9' ? hex[2 * i + 1] - '0' : hex[2 * i + 1] - 'a' + 10;
    if (b[i] != (uint8_t)(hi * 16 + lo)) return 0;
  }
  return 1;
}
static void unhex(uint8_t *o, const char *hex, int n) {
  for (int i = 0; i < n; i++) {
    int hi = hex[2 * i] <= '9' ? hex[2 * i] - '0' : hex[2 * i] - 'a' + 10;
    int lo = hex[2 * i + 1] <= '9' ? hex[2 * i + 1] - '0' : hex[2 * i + 1] - 'a' + 10;
    o[i] = (uint8_t)(hi * 16 + lo);
  }
}

// =================================================================== AES-NI
#ifdef CR_AES
#define KGA_CASES(X) X(0x00) X(0x01) X(0x02) X(0x04) X(0x08) X(0x10) X(0x20) X(0x40) X(0x80) X(0x1b) X(0x36) X(0xff) X(0x55) X(0xaa) X(0x7f) X(0xc3)
static __m128i kga_i(__m128i x, unsigned sel) {
#define C(I) if (sel-- == 0) return _mm_aeskeygenassist_si128(x, I);
  KGA_CASES(C)
#undef C
  return x;
}
static uint32_t rotsub_rcon(uint32_t w, unsigned rc) { // RotWord(SubWord(w)) ^ Rcon, via keygenassist
  __m128i x = _mm_set_epi32(0, 0, (int)w, 0);
  __m128i r;
  switch (rc) {
#define C(I) case I: r = _mm_aeskeygenassist_si128(x, I); break;
  C(0x01) C(0x02) C(0x04) C(0x08) C(0x10) C(0x20) C(0x40) C(0x80) C(0x1b) C(0x36)
#undef C
  default: r = x;
  }
  return (uint32_t)_mm_cvtsi128_si32(_mm_srli_si128(r, 4));
}
static uint32_t subword(uint32_t w) {
  return (uint32_t)_mm_cvtsi128_si32(_mm_aeskeygenassist_si128(_mm_set_epi32(0, 0, (int)w, 0), 0));
}
static void expand(const uint8_t *key, int Nk, __m128i *rk) {
  static const uint8_t rcon[11] = {0, 1, 2, 4, 8, 16, 32, 64, 128, 0x1b, 0x36};
  int Nr = Nk + 6;
  uint32_t w[60];
  for (int i = 0; i < Nk; i++)
    w[i] = (uint32_t)key[4 * i] | (uint32_t)key[4 * i + 1] << 8 | (uint32_t)key[4 * i + 2] << 16 | (uint32_t)key[4 * i + 3] << 24;
  for (int i = Nk; i < 4 * (Nr + 1); i++) {
    uint32_t t = w[i - 1];
    if (i % Nk == 0) t = rotsub_rcon(t, rcon[i / Nk]);
    else if (Nk > 6 && i % Nk == 4) t = subword(t);
    w[i] = w[i - Nk] ^ t;
  }
  for (int j = 0; j <= Nr; j++)
    rk[j] = _mm_set_epi32((int)w[4 * j + 3], (int)w[4 * j + 2], (int)w[4 * j + 1], (int)w[4 * j]);
}
static __m128i encrypt(__m128i s, const __m128i *rk, int Nr) {
  s = _mm_xor_si128(s, rk[0]);
  for (int r = 1; r < Nr; r++) s = _mm_aesenc_si128(s, rk[r]);
  return _mm_aesenclast_si128(s, rk[Nr]);
}
static __m128i decrypt(__m128i s, const __m128i *rk, int Nr) { // equivalent inverse cipher
  __m128i dk[15];
  dk[0] = rk[Nr];
  for (int r = 1; r < Nr; r++) dk[r] = _mm_aesimc_si128(rk[Nr - r]);
  dk[Nr] = rk[0];
  s = _mm_xor_si128(s, dk[0]);
  for (int r = 1; r < Nr; r++) s = _mm_aesdec_si128(s, dk[r]);
  return _mm_aesdeclast_si128(s, dk[Nr]);
}

static void aes_tests(void) {
  uint64_t h[7] = {0};
  for (int i = 0; i < ITERS; i++) {
    __m128i a = rnd128(), k = rnd128();
    h[0] = fnv_m128(h[0] ? h[0] : 0xcbf29ce484222325ull, _mm_aesenc_si128(a, k));
    h[1] = fnv_m128(h[1] ? h[1] : 0xcbf29ce484222325ull, _mm_aesenclast_si128(a, k));
    h[2] = fnv_m128(h[2] ? h[2] : 0xcbf29ce484222325ull, _mm_aesdec_si128(a, k));
    h[3] = fnv_m128(h[3] ? h[3] : 0xcbf29ce484222325ull, _mm_aesdeclast_si128(a, k));
    h[4] = fnv_m128(h[4] ? h[4] : 0xcbf29ce484222325ull, _mm_aesimc_si128(a));
    h[5] = fnv_m128(h[5] ? h[5] : 0xcbf29ce484222325ull, kga_i(a, (unsigned)i & 15));
  }
  put("aesenc", h[0]); put("aesenclast", h[1]); put("aesdec", h[2]); put("aesdeclast", h[3]);
  put("aesimc", h[4]); put("aeskeygenassist", h[5]);
  // the S-box and its inverse, all 256 inputs (all 16 bytes equal: ShiftRows is the identity)
  uint64_t hs = 0xcbf29ce484222325ull, hi = 0xcbf29ce484222325ull;
  uint8_t sb[256], isb[256];
  for (int v = 0; v < 256; v++) {
    uint8_t t[16];
    _mm_storeu_si128((__m128i *)t, _mm_aesenclast_si128(_mm_set1_epi8((char)v), _mm_setzero_si128()));
    sb[v] = t[0]; for (int j = 1; j < 16; j++) if (t[j] != t[0]) sb[v] = 0; // all lanes must agree
    hs = fnv_byte(hs, sb[v]);
    _mm_storeu_si128((__m128i *)t, _mm_aesdeclast_si128(_mm_set1_epi8((char)v), _mm_setzero_si128()));
    isb[v] = t[0];
    hi = fnv_byte(hi, isb[v]);
  }
  put("sbox_all256", hs); put("invsbox_all256", hi);
  // FIPS-197 appendix: S(0x53) = 0xed, S(0x00) = 0x63, S(0xff) = 0x16 and the inverse
  put("sbox_known", (uint64_t)(sb[0x53] == 0xed && sb[0] == 0x63 && sb[0xff] == 0x16 && isb[0xed] == 0x53 && isb[0x63] == 0x00));
  int inv_ok = 1;
  for (int v = 0; v < 256; v++) inv_ok &= isb[sb[v]] == v;
  put("sbox_inverse_ok", (uint64_t)inv_ok);
  // single-bit and single-byte inputs
  uint64_t hb = 0xcbf29ce484222325ull;
  for (int bit = 0; bit < 128; bit++) {
    uint8_t t[16] = {0}; t[bit / 8] = (uint8_t)(1 << (bit % 8));
    __m128i a = _mm_loadu_si128((const __m128i *)t);
    hb = fnv_m128(hb, _mm_aesenc_si128(a, _mm_setzero_si128()));
    hb = fnv_m128(hb, _mm_aesdec_si128(a, _mm_setzero_si128()));
    hb = fnv_m128(hb, _mm_aesimc_si128(a));
  }
  put("aes_single_bits", hb);
  // ---- FIPS-197 appendix C: full encrypt / decrypt with the intrinsics
  static const char *keyhex[3] = {"000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f1011121314151617",
                                  "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"};
  static const char *cthex[3] = {"69c4e0d86a7b0430d8cdb78070b4c55a", "dda97ca4864cdfe06eaf70a0ec0d7191", "8ea2b7ca516745bfeafc49904b496089"};
  static const char *names_e[3] = {"fips197_aes128_encrypt", "fips197_aes192_encrypt", "fips197_aes256_encrypt"};
  static const char *names_d[3] = {"fips197_aes128_decrypt", "fips197_aes192_decrypt", "fips197_aes256_decrypt"};
  uint8_t pt[16], key[32], got[16];
  unhex(pt, "00112233445566778899aabbccddeeff", 16);
  for (int k = 0; k < 3; k++) {
    int Nk = 4 + 2 * k;
    __m128i rk[15];
    unhex(key, keyhex[k], 4 * Nk);
    expand(key, Nk, rk);
    _mm_storeu_si128((__m128i *)got, encrypt(_mm_loadu_si128((const __m128i *)pt), rk, Nk + 6));
    put(names_e[k], (uint64_t)eqhex(got, cthex[k], 16));
    uint8_t ct[16];
    unhex(ct, cthex[k], 16);
    _mm_storeu_si128((__m128i *)got, decrypt(_mm_loadu_si128((const __m128i *)ct), rk, Nk + 6));
    put(names_d[k], (uint64_t)eqhex(got, "00112233445566778899aabbccddeeff", 16));
  }
  // FIPS-197 appendix A.1 key expansion: AES-128 key 2b7e1516 28aed2a6 abf71588 09cf4f3c, last round key d014f9a8 c9ee2589 e13f0cc8 b6630ca6
  {
    uint8_t k128[16]; __m128i rk[11];
    unhex(k128, "2b7e151628aed2a6abf7158809cf4f3c", 16);
    expand(k128, 4, rk);
    _mm_storeu_si128((__m128i *)got, rk[10]);
    put("fips197_a1_last_round_key", (uint64_t)eqhex(got, "d014f9a8c9ee2589e13f0cc8b6630ca6", 16));
  }
  // random full ciphers: encrypt/decrypt round trip and a hash of 1000 encryptions per key size
  for (int k = 0; k < 3; k++) {
    int Nk = 4 + 2 * k;
    uint64_t hh = 0xcbf29ce484222325ull, rt = 1;
    for (int t = 0; t < 1000; t++) {
      uint8_t kk[32]; __m128i rk[15];
      for (int j = 0; j < 32; j++) kk[j] = (uint8_t)rnd();
      expand(kk, Nk, rk);
      __m128i a = rnd128(), e = encrypt(a, rk, Nk + 6);
      hh = fnv_m128(hh, e);
      __m128i d = decrypt(e, rk, Nk + 6);
      rt &= _mm_movemask_epi8(_mm_cmpeq_epi8(a, d)) == 0xFFFF;
    }
    static const char *nh[3] = {"aes128_random_blocks", "aes192_random_blocks", "aes256_random_blocks"};
    static const char *nr[3] = {"aes128_roundtrip", "aes192_roundtrip", "aes256_roundtrip"};
    put(nh[k], hh); put(nr[k], rt);
  }
}
#endif

// ================================================================ PCLMULQDQ
#ifdef CR_PCLMUL
#define IMMS(X) X(0x00) X(0x01) X(0x10) X(0x11) X(0x0e) X(0x1f) X(0xee) X(0xef) X(0xfe) X(0xff) X(0x2a) X(0x75)
static uint64_t hclmul(unsigned which, int iters) {
  uint64_t h = 0xcbf29ce484222325ull;
  for (int i = 0; i < iters; i++) {
    __m128i a = rnd128(), b = rnd128(), r = _mm_setzero_si128();
    unsigned k = which;
#define C(I) if (k-- == 0) r = _mm_clmulepi64_si128(a, b, I);
    IMMS(C)
#undef C
    h = fnv_m128(h, r);
  }
  return h;
}
// every imm8 (the instruction reads only bits 0 and 4), 64 random pairs each
#define IMM16(X, h) X(h##0) X(h##1) X(h##2) X(h##3) X(h##4) X(h##5) X(h##6) X(h##7) \
  X(h##8) X(h##9) X(h##a) X(h##b) X(h##c) X(h##d) X(h##e) X(h##f)
#define IMM256(X) IMM16(X, 0x0) IMM16(X, 0x1) IMM16(X, 0x2) IMM16(X, 0x3) IMM16(X, 0x4) IMM16(X, 0x5) \
  IMM16(X, 0x6) IMM16(X, 0x7) IMM16(X, 0x8) IMM16(X, 0x9) IMM16(X, 0xa) IMM16(X, 0xb) IMM16(X, 0xc) \
  IMM16(X, 0xd) IMM16(X, 0xe) IMM16(X, 0xf)
static uint64_t hclmul_all_imm(void) {
  uint64_t h = 0xcbf29ce484222325ull;
  for (unsigned imm = 0; imm < 256; imm++)
    for (int i = 0; i < 64; i++) {
      __m128i a = rnd128(), b = rnd128(), r = _mm_setzero_si128();
      switch (imm) {
#define C(I) case I: r = _mm_clmulepi64_si128(a, b, I); break;
      IMM256(C)
#undef C
      }
      h = fnv_m128(h, r);
    }
  return h;
}
// edge operands: 0, all ones, every single bit, every 4th / alternate bits, masks; all pairs,
// the 4 half selections (different values in the other half)
static uint64_t hclmul_edge(void) {
  uint64_t v[96], h = 0xcbf29ce484222325ull;
  int n = 0;
  v[n++] = 0; v[n++] = ~0ull; v[n++] = 0x5555555555555555ull; v[n++] = 0xAAAAAAAAAAAAAAAAull;
  for (int k = 0; k < 4; k++) v[n++] = 0x1111111111111111ull << k;
  for (int i = 0; i < 64; i++) v[n++] = 1ull << i;
  for (int i = 0; i < 64; i += 8) { v[n++] = ~(1ull << i); v[n++] = (2ull << (i + 7)) - 1; }
  for (int i = 0; i < n; i++)
    for (int j = 0; j < n; j++) {
      __m128i a = _mm_set_epi64x((long long)v[i], (long long)~v[j]), b = _mm_set_epi64x((long long)v[i], (long long)v[j]);
      h = fnv_m128(h, _mm_clmulepi64_si128(a, b, 0x00));
      h = fnv_m128(h, _mm_clmulepi64_si128(a, b, 0x01));
      h = fnv_m128(h, _mm_clmulepi64_si128(a, b, 0x10));
      h = fnv_m128(h, _mm_clmulepi64_si128(a, b, 0x11));
    }
  return h;
}
// 128x128 polynomial product mod x^128+x^7+x^2+x+1 in GCM bit order, plain C
static void to_poly(uint64_t p[2], const uint8_t *b) {
  p[0] = p[1] = 0;
  for (int i = 0; i < 128; i++)
    if ((b[i / 8] >> (7 - i % 8)) & 1) p[i / 64] |= 1ull << (i % 64);
}
static void from_poly(uint8_t *b, const uint64_t p[2]) {
  for (int i = 0; i < 16; i++) b[i] = 0;
  for (int i = 0; i < 128; i++)
    if ((p[i / 64] >> (i % 64)) & 1) b[i / 8] |= (uint8_t)(1 << (7 - i % 8));
}
static void gf_mul(uint8_t *out, const uint8_t *x, const uint8_t *y) {
  uint64_t a[2], b[2], P[4];
  to_poly(a, x); to_poly(b, y);
  __m128i A = _mm_set_epi64x((long long)a[1], (long long)a[0]), B = _mm_set_epi64x((long long)b[1], (long long)b[0]);
  uint64_t l[2], m1[2], m2[2], hh[2];
  _mm_storeu_si128((__m128i *)l, _mm_clmulepi64_si128(A, B, 0x00));
  _mm_storeu_si128((__m128i *)m1, _mm_clmulepi64_si128(A, B, 0x10));
  _mm_storeu_si128((__m128i *)m2, _mm_clmulepi64_si128(A, B, 0x01));
  _mm_storeu_si128((__m128i *)hh, _mm_clmulepi64_si128(A, B, 0x11));
  P[0] = l[0]; P[1] = l[1] ^ m1[0] ^ m2[0]; P[2] = hh[0] ^ m1[1] ^ m2[1]; P[3] = hh[1];
  for (int k = 255; k >= 128; k--)
    if ((P[k / 64] >> (k % 64)) & 1) {
      P[k / 64] ^= 1ull << (k % 64);
      int s = k - 128;
      static const int taps[4] = {0, 1, 2, 7};
      for (int t = 0; t < 4; t++) { int q = s + taps[t]; P[q / 64] ^= 1ull << (q % 64); }
    }
  uint64_t r[2] = {P[0], P[1]};
  from_poly(out, r);
}
static void pclmul_tests(void) {
  static const char *nm[12] = {"clmul_imm00", "clmul_imm01", "clmul_imm10", "clmul_imm11", "clmul_imm0e", "clmul_imm1f",
                               "clmul_immee", "clmul_immef", "clmul_immfe", "clmul_immff", "clmul_imm2a", "clmul_imm75"};
  for (unsigned w = 0; w < 12; w++) put(nm[w], hclmul(w, w < 4 ? ITERS : ITERS / 5));
  put("clmul_imm_all256", hclmul_all_imm());
  put("clmul_edge", hclmul_edge());
  // small known products and identities (carry-less: 3*3 = 5, 0x11*0x11 = 0x101, x*1 = x)
  uint64_t r[2];
  _mm_storeu_si128((__m128i *)r, _mm_clmulepi64_si128(_mm_set_epi64x(0, 3), _mm_set_epi64x(0, 3), 0x00));
  int ok = r[0] == 5 && r[1] == 0;
  _mm_storeu_si128((__m128i *)r, _mm_clmulepi64_si128(_mm_set_epi64x(0, 0x11), _mm_set_epi64x(0, 0x11), 0x00));
  ok &= r[0] == 0x101 && r[1] == 0;
  _mm_storeu_si128((__m128i *)r, _mm_clmulepi64_si128(_mm_set_epi64x(0, (long long)0x8000000000000000ull), _mm_set_epi64x(0, 2), 0x00));
  ok &= r[0] == 0 && r[1] == 1;                  // x^63 * x = x^64
  _mm_storeu_si128((__m128i *)r, _mm_clmulepi64_si128(_mm_set_epi64x(0, -1), _mm_set_epi64x(0, -1), 0x00));
  ok &= r[0] == 0x5555555555555555ull && r[1] == 0x5555555555555555ull; // (all ones)^2 = squaring spreads the bits
  _mm_storeu_si128((__m128i *)r, _mm_clmulepi64_si128(_mm_set_epi64x(7, 0), _mm_set_epi64x(5, 0), 0x11));
  ok &= r[0] == 0x1b && r[1] == 0;               // 7 * 5 = 0b111 * 0b101 = 0b11011 = 0x1b
  put("clmul_known", (uint64_t)ok);
  // GCM spec test case 2: K = 0, IV = 0, P = 0^128. H = AES_K(0), C = 0388dace60b6a392f328c2b971b2fe78,
  // tag = GHASH(H, {}, C) xor AES_K(IV || 1)
  uint8_t H[16], C[16], Len[16] = {0}, X[16], E[16], T[16];
  unhex(H, "66e94bd4ef8a2c3b884cfa59ca342b2e", 16);
  unhex(C, "0388dace60b6a392f328c2b971b2fe78", 16);
  unhex(E, "58e2fccefa7e3061367f1d57a4e7455a", 16);
  Len[15] = 0x80; // 128 bits of ciphertext, 0 bits of AAD
  gf_mul(X, C, H);
  for (int i = 0; i < 16; i++) X[i] ^= Len[i];
  gf_mul(X, X, H);
  for (int i = 0; i < 16; i++) T[i] = X[i] ^ E[i];
  put("ghash_gcm_testcase2_tag", (uint64_t)eqhex(T, "ab6e47d42cec13bdf53a67b21257bddf", 16));
  // GCM test case 3 first block: H = b83b533708bf535d0aa6e52980d53b78, X1 = C1 * H, with C1 = 42831ec2217774244b7221b784d0d49c
  uint8_t H3[16], C3[16], X3[16];
  unhex(H3, "b83b533708bf535d0aa6e52980d53b78", 16);
  unhex(C3, "42831ec2217774244b7221b784d0d49c", 16);
  gf_mul(X3, C3, H3);
  uint64_t hg = 0xcbf29ce484222325ull;
  for (int i = 0; i < 16; i++) hg = fnv_byte(hg, X3[i]);
  put("ghash_gcm_testcase3_block", hg);
  // GHASH of random blocks (hash only: oracle comparison)
  uint64_t hr = 0xcbf29ce484222325ull;
  for (int t = 0; t < 200; t++) {
    uint8_t a[16], b[16], o[16];
    for (int j = 0; j < 16; j++) { a[j] = (uint8_t)rnd(); b[j] = (uint8_t)rnd(); }
    gf_mul(o, a, b);
    for (int j = 0; j < 16; j++) hr = fnv_byte(hr, o[j]);
  }
  put("ghash_random_products", hr);
}
#endif

// ===================================================================== SHA
#ifdef CR_SHA
#define IMM4(X) X(0) X(1) X(2) X(3)
static uint64_t hsha(int which) {
  uint64_t h = 0xcbf29ce484222325ull;
  for (int i = 0; i < ITERS; i++) {
    __m128i a = rnd128(), b = rnd128(), c = rnd128(), r = a;
    switch (which) {
    case 0: r = _mm_sha1rnds4_epu32(a, b, 0); break;
    case 1: r = _mm_sha1rnds4_epu32(a, b, 1); break;
    case 2: r = _mm_sha1rnds4_epu32(a, b, 2); break;
    case 3: r = _mm_sha1rnds4_epu32(a, b, 3); break;
    case 4: r = _mm_sha1nexte_epu32(a, b); break;
    case 5: r = _mm_sha1msg1_epu32(a, b); break;
    case 6: r = _mm_sha1msg2_epu32(a, b); break;
    case 7: r = _mm_sha256rnds2_epu32(a, b, c); break;
    case 8: r = _mm_sha256msg1_epu32(a, b); break;
    case 9: r = _mm_sha256msg2_epu32(a, b); break;
    }
    h = fnv_m128(h, r);
  }
  return h;
}
static uint32_t be32(const uint8_t *p) { return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3]; }

static void sha1_block(uint32_t st[5], const uint8_t *p) {
  uint32_t w[16];
  for (int i = 0; i < 16; i++) w[i] = be32(p + 4 * i);
  __m128i W[4];
  for (int k = 0; k < 4; k++) W[k] = _mm_set_epi32((int)w[4 * k], (int)w[4 * k + 1], (int)w[4 * k + 2], (int)w[4 * k + 3]);
  __m128i ABCD = _mm_set_epi32((int)st[0], (int)st[1], (int)st[2], (int)st[3]);
  __m128i Esave = _mm_set_epi32((int)st[4], 0, 0, 0), ABCDsave = ABCD, prev = ABCD, X;
  for (int g = 0; g < 20; g++) {
    __m128i Wg;
    if (g < 4) Wg = W[g];
    else {
      W[g % 4] = _mm_sha1msg2_epu32(_mm_xor_si128(_mm_sha1msg1_epu32(W[g % 4], W[(g + 1) % 4]), W[(g + 2) % 4]), W[(g + 3) % 4]);
      Wg = W[g % 4];
    }
    X = g == 0 ? _mm_add_epi32(Esave, Wg) : _mm_sha1nexte_epu32(prev, Wg);
    prev = ABCD;
    if (g < 5) ABCD = _mm_sha1rnds4_epu32(ABCD, X, 0);
    else if (g < 10) ABCD = _mm_sha1rnds4_epu32(ABCD, X, 1);
    else if (g < 15) ABCD = _mm_sha1rnds4_epu32(ABCD, X, 2);
    else ABCD = _mm_sha1rnds4_epu32(ABCD, X, 3);
  }
  __m128i E = _mm_sha1nexte_epu32(prev, Esave);
  ABCD = _mm_add_epi32(ABCD, ABCDsave);
  uint32_t t[4];
  _mm_storeu_si128((__m128i *)t, ABCD);
  st[0] = (uint32_t)t[3]; st[1] = t[2]; st[2] = t[1]; st[3] = t[0];
  _mm_storeu_si128((__m128i *)t, E);
  st[4] = t[3];
}

static const uint32_t K256[64] = {
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2};

static void sha256_block(uint32_t st[8], const uint8_t *p) {
  uint32_t w[16];
  for (int i = 0; i < 16; i++) w[i] = be32(p + 4 * i);
  __m128i W[4];
  for (int k = 0; k < 4; k++) W[k] = _mm_set_epi32((int)w[4 * k + 3], (int)w[4 * k + 2], (int)w[4 * k + 1], (int)w[4 * k]);
  __m128i S0 = _mm_set_epi32((int)st[0], (int)st[1], (int)st[4], (int)st[5]); // A B E F
  __m128i S1 = _mm_set_epi32((int)st[2], (int)st[3], (int)st[6], (int)st[7]); // C D G H
  __m128i S0s = S0, S1s = S1;
  for (int g = 0; g < 16; g++) {
    __m128i Wg;
    if (g < 4) Wg = W[g];
    else {
      __m128i t = _mm_add_epi32(_mm_sha256msg1_epu32(W[g % 4], W[(g + 1) % 4]), _mm_alignr_epi8(W[(g + 3) % 4], W[(g + 2) % 4], 4));
      W[g % 4] = _mm_sha256msg2_epu32(t, W[(g + 3) % 4]);
      Wg = W[g % 4];
    }
    __m128i M = _mm_add_epi32(Wg, _mm_set_epi32((int)K256[4 * g + 3], (int)K256[4 * g + 2], (int)K256[4 * g + 1], (int)K256[4 * g]));
    S1 = _mm_sha256rnds2_epu32(S1, S0, M);
    M = _mm_shuffle_epi32(M, 0x0E);
    S0 = _mm_sha256rnds2_epu32(S0, S1, M);
  }
  S0 = _mm_add_epi32(S0, S0s);
  S1 = _mm_add_epi32(S1, S1s);
  uint32_t a[4], c[4];
  _mm_storeu_si128((__m128i *)a, S0);
  _mm_storeu_si128((__m128i *)c, S1);
  st[0] = a[3]; st[1] = a[2]; st[4] = a[1]; st[5] = a[0];
  st[2] = c[3]; st[3] = c[2]; st[6] = c[1]; st[7] = c[0];
}

static void md_pad_run(void (*blk)(uint32_t *, const uint8_t *), uint32_t *st, const uint8_t *msg, unsigned len) {
  uint8_t b[128];
  unsigned i = 0;
  for (; i + 64 <= len; i += 64) blk(st, msg + i);
  unsigned r = len - i, n = 0;
  for (; n < r; n++) b[n] = msg[i + n];
  b[n++] = 0x80;
  unsigned total = r < 56 ? 64 : 128;
  while (n < total - 8) b[n++] = 0;
  uint64_t bits = (uint64_t)len * 8;
  for (int k = 7; k >= 0; k--) b[n++] = (uint8_t)(bits >> (8 * k));
  blk(st, b);
  if (total == 128) blk(st, b + 64);
}
static int hash_is(int sha256, const char *msg, unsigned len, const char *hex) {
  uint32_t s1[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u, 0xC3D2E1F0u};
  uint32_t s2[8] = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au, 0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
  uint32_t *st = sha256 ? s2 : s1;
  md_pad_run(sha256 ? sha256_block : sha1_block, st, (const uint8_t *)msg, len);
  int n = sha256 ? 8 : 5;
  uint8_t out[32];
  for (int i = 0; i < n; i++) { out[4 * i] = (uint8_t)(st[i] >> 24); out[4 * i + 1] = (uint8_t)(st[i] >> 16); out[4 * i + 2] = (uint8_t)(st[i] >> 8); out[4 * i + 3] = (uint8_t)st[i]; }
  return eqhex(out, hex, 4 * n);
}
static void sha_tests(void) {
  static const char *nm[10] = {"sha1rnds4_f0", "sha1rnds4_f1", "sha1rnds4_f2", "sha1rnds4_f3", "sha1nexte", "sha1msg1",
                               "sha1msg2", "sha256rnds2", "sha256msg1", "sha256msg2"};
  for (int w = 0; w < 10; w++) put(nm[w], hsha(w));
  const char *m448 = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
  put("sha1_kat_abc", (uint64_t)hash_is(0, "abc", 3, "a9993e364706816aba3e25717850c26c9cd0d89d"));
  put("sha1_kat_empty", (uint64_t)hash_is(0, "", 0, "da39a3ee5e6b4b0d3255bfef95601890afd80709"));
  put("sha1_kat_448bit", (uint64_t)hash_is(0, m448, 56, "84983e441c3bd26ebaae4aa1f95129e5e54670f1"));
  put("sha256_kat_abc", (uint64_t)hash_is(1, "abc", 3, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
  put("sha256_kat_empty", (uint64_t)hash_is(1, "", 0, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
  put("sha256_kat_448bit", (uint64_t)hash_is(1, m448, 56, "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"));
  // one-million 'a' is too slow under an emulator; a 3-block message (200 x 'a') hashed for the oracle comparison
  uint32_t s1[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u, 0xC3D2E1F0u};
  uint32_t s2[8] = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au, 0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
  uint8_t buf[3000];
  for (int i = 0; i < 3000; i++) buf[i] = (uint8_t)rnd();
  md_pad_run(sha1_block, s1, buf, 3000);
  md_pad_run(sha256_block, s2, buf, 3000);
  uint64_t h1 = 0xcbf29ce484222325ull, h2 = h1;
  for (int i = 0; i < 5; i++) h1 = fnv_u64(h1, s1[i]);
  for (int i = 0; i < 8; i++) h2 = fnv_u64(h2, s2[i]);
  put("sha1_3000_random_bytes", h1); put("sha256_3000_random_bytes", h2);
}
#endif

// ============================================================ VAES / VPCLMUL
#ifdef CR_VAES
static void vaes_tests(void) {
  uint64_t h[4] = {0, 0, 0, 0};
  for (int i = 0; i < ITERS / 2; i++) {
    __m256i a = _mm256_set_m128i(rnd128(), rnd128()), k = _mm256_set_m128i(rnd128(), rnd128());
    uint64_t t[4];
    __m256i r[4] = {_mm256_aesenc_epi128(a, k), _mm256_aesenclast_epi128(a, k), _mm256_aesdec_epi128(a, k), _mm256_aesdeclast_epi128(a, k)};
    for (int j = 0; j < 4; j++) {
      _mm256_storeu_si256((__m256i *)t, r[j]);
      if (!h[j]) h[j] = 0xcbf29ce484222325ull;
      for (int q = 0; q < 4; q++) h[j] = fnv_u64(h[j], t[q]);
    }
  }
  put("vaes256_enc", h[0]); put("vaes256_enclast", h[1]); put("vaes256_dec", h[2]); put("vaes256_declast", h[3]);
#ifdef CR_AVX512
  for (int j = 0; j < 4; j++) h[j] = 0;
  for (int i = 0; i < ITERS / 4; i++) {
    __m512i a = _mm512_set_epi64((long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd());
    __m512i k = _mm512_set_epi64((long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd());
    uint64_t t[8];
    __m512i r[4] = {_mm512_aesenc_epi128(a, k), _mm512_aesenclast_epi128(a, k), _mm512_aesdec_epi128(a, k), _mm512_aesdeclast_epi128(a, k)};
    for (int j = 0; j < 4; j++) {
      _mm512_storeu_si512((void *)t, r[j]);
      if (!h[j]) h[j] = 0xcbf29ce484222325ull;
      for (int q = 0; q < 8; q++) h[j] = fnv_u64(h[j], t[q]);
    }
  }
  put("vaes512_enc", h[0]); put("vaes512_enclast", h[1]); put("vaes512_dec", h[2]); put("vaes512_declast", h[3]);
#endif
}
#endif
#ifdef CR_VPCLMUL
static void vpclmul_tests(void) {
  uint64_t h[4] = {0, 0, 0, 0};
  for (int i = 0; i < ITERS / 2; i++) {
    __m256i a = _mm256_set_m128i(rnd128(), rnd128()), b = _mm256_set_m128i(rnd128(), rnd128());
    __m256i r[4] = {_mm256_clmulepi64_epi128(a, b, 0x00), _mm256_clmulepi64_epi128(a, b, 0x01), _mm256_clmulepi64_epi128(a, b, 0x10), _mm256_clmulepi64_epi128(a, b, 0x11)};
    uint64_t t[4];
    for (int j = 0; j < 4; j++) {
      _mm256_storeu_si256((__m256i *)t, r[j]);
      if (!h[j]) h[j] = 0xcbf29ce484222325ull;
      for (int q = 0; q < 4; q++) h[j] = fnv_u64(h[j], t[q]);
    }
  }
  put("vpclmul256_00", h[0]); put("vpclmul256_01", h[1]); put("vpclmul256_10", h[2]); put("vpclmul256_11", h[3]);
#ifdef CR_AVX512
  for (int j = 0; j < 4; j++) h[j] = 0;
  for (int i = 0; i < ITERS / 4; i++) {
    __m512i a = _mm512_set_epi64((long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd());
    __m512i b = _mm512_set_epi64((long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd(), (long long)rnd());
    __m512i r[4] = {_mm512_clmulepi64_epi128(a, b, 0x00), _mm512_clmulepi64_epi128(a, b, 0x01), _mm512_clmulepi64_epi128(a, b, 0x10), _mm512_clmulepi64_epi128(a, b, 0x11)};
    uint64_t t[8];
    for (int j = 0; j < 4; j++) {
      _mm512_storeu_si512((void *)t, r[j]);
      if (!h[j]) h[j] = 0xcbf29ce484222325ull;
      for (int q = 0; q < 8; q++) h[j] = fnv_u64(h[j], t[q]);
    }
  }
  put("vpclmul512_00", h[0]); put("vpclmul512_01", h[1]); put("vpclmul512_10", h[2]); put("vpclmul512_11", h[3]);
#endif
}
#endif

int main(void) {
#ifdef CR_AES
  aes_tests();
#endif
#ifdef CR_PCLMUL
  pclmul_tests();
#endif
#ifdef CR_SHA
  sha_tests();
#endif
#ifdef CR_VAES
  vaes_tests();
#endif
#ifdef CR_VPCLMUL
  vpclmul_tests();
#endif
  return 0;
}
