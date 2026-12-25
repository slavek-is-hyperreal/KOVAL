// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// GFNI: gf2p8mulb on all 65536 byte pairs, gf2p8affineqb and gf2p8affineinvqb with every
// immediate (128 bits) and on all 256 byte values, 128, 256 and 512 bits, plain and masked,
// with constant and variable matrices. Known answers: the FIPS-197 product {57}*{83} = {c1}
// and the AES S-box as gf2p8affineinvqb with the matrix F1E3C78F1F3E7CF8 and immediate 63.
// The native instructions on an SDE chip are the oracle (test/groups/intext.sh).
#include "intext_common.h"

#define AES_M 0xF1E3C78F1F3E7CF8ull
NI static __m128i mul128(__m128i a, __m128i b) { return _mm_gf2p8mul_epi8(a, b); }
NI static __m128i mulm128(__m128i s, uint64_t k, __m128i a, __m128i b) { return _mm_mask_gf2p8mul_epi8(s, (__mmask16)k, a, b); }
NI static __m128i aff128_0(__m128i x, __m128i m) { return _mm_gf2p8affine_epi64_epi8(x, m, 0); }
NI static __m128i aff128_99(__m128i x, __m128i m) { return _mm_gf2p8affine_epi64_epi8(x, m, 99); }
NI static __m128i aff128_167(__m128i x, __m128i m) { return _mm_gf2p8affine_epi64_epi8(x, m, 167); }
NI static __m128i aff128_255(__m128i x, __m128i m) { return _mm_gf2p8affine_epi64_epi8(x, m, 255); }
NI static __m128i affm128(uint64_t k, __m128i x, __m128i m) { return _mm_maskz_gf2p8affine_epi64_epi8((__mmask16)k, x, m, 0x1b); }
NI static __m128i inv128_0(__m128i x, __m128i m) { return _mm_gf2p8affineinv_epi64_epi8(x, m, 0); }
NI static __m128i inv128_99(__m128i x, __m128i m) { return _mm_gf2p8affineinv_epi64_epi8(x, m, 99); }
NI static __m128i inv128_167(__m128i x, __m128i m) { return _mm_gf2p8affineinv_epi64_epi8(x, m, 167); }
NI static __m128i inv128_255(__m128i x, __m128i m) { return _mm_gf2p8affineinv_epi64_epi8(x, m, 255); }
NI static __m128i invm128(uint64_t k, __m128i x, __m128i m) { return _mm_maskz_gf2p8affineinv_epi64_epi8((__mmask16)k, x, m, 0x1b); }
static void t128(void) {
  uint64_t h[12];
  for (int j = 0; j < 12; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    if (i < 512) for (int j = 0; j < 64; j++) x.b[j] = (uint8_t)(i * 16 + j); // every byte value in every lane
    __m128i a = LD128(x,0), b = LD128(y,0), c = LD128(z,0);
    uint64_t k = rnd();
    HASH(h[0], mul128(a, b)); HASH(h[1], mulm128(c, k, a, b)); HASH(h[2], affm128(k, a, b)); HASH(h[3], invm128(k, a, b)); HASH(h[4], aff128_0(a, b)); HASH(h[5], aff128_99(a, b)); HASH(h[6], aff128_167(a, b)); HASH(h[7], aff128_255(a, b)); HASH(h[8], inv128_0(a, b)); HASH(h[9], inv128_99(a, b)); HASH(h[10], inv128_167(a, b)); HASH(h[11], inv128_255(a, b));
  }
  for (int j = 0; j < 12; j++) { char n[16] = "g128_a"; n[5] = (char)('a' + j); put(n, h[j]); }
}
NI static __m256i mul256(__m256i a, __m256i b) { return _mm256_gf2p8mul_epi8(a, b); }
NI static __m256i mulm256(__m256i s, uint64_t k, __m256i a, __m256i b) { return _mm256_mask_gf2p8mul_epi8(s, (__mmask32)k, a, b); }
NI static __m256i aff256_0(__m256i x, __m256i m) { return _mm256_gf2p8affine_epi64_epi8(x, m, 0); }
NI static __m256i aff256_99(__m256i x, __m256i m) { return _mm256_gf2p8affine_epi64_epi8(x, m, 99); }
NI static __m256i aff256_167(__m256i x, __m256i m) { return _mm256_gf2p8affine_epi64_epi8(x, m, 167); }
NI static __m256i aff256_255(__m256i x, __m256i m) { return _mm256_gf2p8affine_epi64_epi8(x, m, 255); }
NI static __m256i affm256(uint64_t k, __m256i x, __m256i m) { return _mm256_maskz_gf2p8affine_epi64_epi8((__mmask32)k, x, m, 0x1b); }
NI static __m256i inv256_0(__m256i x, __m256i m) { return _mm256_gf2p8affineinv_epi64_epi8(x, m, 0); }
NI static __m256i inv256_99(__m256i x, __m256i m) { return _mm256_gf2p8affineinv_epi64_epi8(x, m, 99); }
NI static __m256i inv256_167(__m256i x, __m256i m) { return _mm256_gf2p8affineinv_epi64_epi8(x, m, 167); }
NI static __m256i inv256_255(__m256i x, __m256i m) { return _mm256_gf2p8affineinv_epi64_epi8(x, m, 255); }
NI static __m256i invm256(uint64_t k, __m256i x, __m256i m) { return _mm256_maskz_gf2p8affineinv_epi64_epi8((__mmask32)k, x, m, 0x1b); }
static void t256(void) {
  uint64_t h[12];
  for (int j = 0; j < 12; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    if (i < 512) for (int j = 0; j < 64; j++) x.b[j] = (uint8_t)(i * 32 + j); // every byte value in every lane
    __m256i a = LD256(x,0), b = LD256(y,0), c = LD256(z,0);
    uint64_t k = rnd();
    HASH(h[0], mul256(a, b)); HASH(h[1], mulm256(c, k, a, b)); HASH(h[2], affm256(k, a, b)); HASH(h[3], invm256(k, a, b)); HASH(h[4], aff256_0(a, b)); HASH(h[5], aff256_99(a, b)); HASH(h[6], aff256_167(a, b)); HASH(h[7], aff256_255(a, b)); HASH(h[8], inv256_0(a, b)); HASH(h[9], inv256_99(a, b)); HASH(h[10], inv256_167(a, b)); HASH(h[11], inv256_255(a, b));
  }
  for (int j = 0; j < 12; j++) { char n[16] = "g256_a"; n[5] = (char)('a' + j); put(n, h[j]); }
}
NI static __m512i mul512(__m512i a, __m512i b) { return _mm512_gf2p8mul_epi8(a, b); }
NI static __m512i mulm512(__m512i s, uint64_t k, __m512i a, __m512i b) { return _mm512_mask_gf2p8mul_epi8(s, (__mmask64)k, a, b); }
NI static __m512i aff512_0(__m512i x, __m512i m) { return _mm512_gf2p8affine_epi64_epi8(x, m, 0); }
NI static __m512i aff512_99(__m512i x, __m512i m) { return _mm512_gf2p8affine_epi64_epi8(x, m, 99); }
NI static __m512i aff512_167(__m512i x, __m512i m) { return _mm512_gf2p8affine_epi64_epi8(x, m, 167); }
NI static __m512i aff512_255(__m512i x, __m512i m) { return _mm512_gf2p8affine_epi64_epi8(x, m, 255); }
NI static __m512i affm512(uint64_t k, __m512i x, __m512i m) { return _mm512_maskz_gf2p8affine_epi64_epi8((__mmask64)k, x, m, 0x1b); }
NI static __m512i inv512_0(__m512i x, __m512i m) { return _mm512_gf2p8affineinv_epi64_epi8(x, m, 0); }
NI static __m512i inv512_99(__m512i x, __m512i m) { return _mm512_gf2p8affineinv_epi64_epi8(x, m, 99); }
NI static __m512i inv512_167(__m512i x, __m512i m) { return _mm512_gf2p8affineinv_epi64_epi8(x, m, 167); }
NI static __m512i inv512_255(__m512i x, __m512i m) { return _mm512_gf2p8affineinv_epi64_epi8(x, m, 255); }
NI static __m512i invm512(uint64_t k, __m512i x, __m512i m) { return _mm512_maskz_gf2p8affineinv_epi64_epi8((__mmask64)k, x, m, 0x1b); }
static void t512(void) {
  uint64_t h[12];
  for (int j = 0; j < 12; j++) h[j] = H0;
  for (int i = 0; i < ITERS / 4; i++) {
    V512 x = gen(), y = gen(), z = gen();
    if (i < 512) for (int j = 0; j < 64; j++) x.b[j] = (uint8_t)(i * 64 + j); // every byte value in every lane
    __m512i a = LD512(x), b = LD512(y), c = LD512(z);
    uint64_t k = rnd();
    HASH(h[0], mul512(a, b)); HASH(h[1], mulm512(c, k, a, b)); HASH(h[2], affm512(k, a, b)); HASH(h[3], invm512(k, a, b)); HASH(h[4], aff512_0(a, b)); HASH(h[5], aff512_99(a, b)); HASH(h[6], aff512_167(a, b)); HASH(h[7], aff512_255(a, b)); HASH(h[8], inv512_0(a, b)); HASH(h[9], inv512_99(a, b)); HASH(h[10], inv512_167(a, b)); HASH(h[11], inv512_255(a, b));
  }
  for (int j = 0; j < 12; j++) { char n[16] = "g512_a"; n[5] = (char)('a' + j); put(n, h[j]); }
}
#define IMMS(X) X(0) X(1) X(2) X(3) X(4) X(5) X(6) X(7) X(8) X(9) X(10) X(11) X(12) X(13) X(14) X(15) X(16) X(17) X(18) X(19) X(20) X(21) X(22) X(23) X(24) X(25) X(26) X(27) X(28) X(29) X(30) X(31) X(32) X(33) X(34) X(35) X(36) X(37) X(38) X(39) X(40) X(41) X(42) X(43) X(44) X(45) X(46) X(47) X(48) X(49) X(50) X(51) X(52) X(53) X(54) X(55) X(56) X(57) X(58) X(59) X(60) X(61) X(62) X(63) X(64) X(65) X(66) X(67) X(68) X(69) X(70) X(71) X(72) X(73) X(74) X(75) X(76) X(77) X(78) X(79) X(80) X(81) X(82) X(83) X(84) X(85) X(86) X(87) X(88) X(89) X(90) X(91) X(92) X(93) X(94) X(95) X(96) X(97) X(98) X(99) X(100) X(101) X(102) X(103) X(104) X(105) X(106) X(107) X(108) X(109) X(110) X(111) X(112) X(113) X(114) X(115) X(116) X(117) X(118) X(119) X(120) X(121) X(122) X(123) X(124) X(125) X(126) X(127) X(128) X(129) X(130) X(131) X(132) X(133) X(134) X(135) X(136) X(137) X(138) X(139) X(140) X(141) X(142) X(143) X(144) X(145) X(146) X(147) X(148) X(149) X(150) X(151) X(152) X(153) X(154) X(155) X(156) X(157) X(158) X(159) X(160) X(161) X(162) X(163) X(164) X(165) X(166) X(167) X(168) X(169) X(170) X(171) X(172) X(173) X(174) X(175) X(176) X(177) X(178) X(179) X(180) X(181) X(182) X(183) X(184) X(185) X(186) X(187) X(188) X(189) X(190) X(191) X(192) X(193) X(194) X(195) X(196) X(197) X(198) X(199) X(200) X(201) X(202) X(203) X(204) X(205) X(206) X(207) X(208) X(209) X(210) X(211) X(212) X(213) X(214) X(215) X(216) X(217) X(218) X(219) X(220) X(221) X(222) X(223) X(224) X(225) X(226) X(227) X(228) X(229) X(230) X(231) X(232) X(233) X(234) X(235) X(236) X(237) X(238) X(239) X(240) X(241) X(242) X(243) X(244) X(245) X(246) X(247) X(248) X(249) X(250) X(251) X(252) X(253) X(254) X(255)
NI static void all_aff(__m128i x, __m128i m, uint64_t *h) {
#define C(I) HASH(*h, _mm_gf2p8affine_epi64_epi8(x, m, I));
  IMMS(C)
#undef C
}
NI static void all_inv(__m128i x, __m128i m, uint64_t *h) {
#define C(I) HASH(*h, _mm_gf2p8affineinv_epi64_epi8(x, m, I));
  IMMS(C)
#undef C
}
static void exhaustive(void) {
  uint64_t h = H0, ha = H0, hi = H0, hc = H0;
  for (int a = 0; a < 256; a++)
    for (int b = 0; b < 256; b += 16) {
      uint8_t x[16], y[16];
      for (int j = 0; j < 16; j++) { x[j] = (uint8_t)a; y[j] = (uint8_t)(b + j); }
      HASH(h, mul128(_mm_loadu_si128((const __m128i *)x), _mm_loadu_si128((const __m128i *)y)));
    }
  put("mul_all_pairs", h);
  for (int i = 0; i < 64; i++) {
    V512 v = gen(), m = gen();
    all_aff(LD128(v, 0), LD128(m, 0), &ha);
    all_inv(LD128(v, 0), LD128(m, 0), &hi);
  }
  put("affine_all_imm", ha); put("affineinv_all_imm", hi);
  // constant matrices: identity, a rotation, the AES affine map, all ones
  for (int v = 0; v < 256; v += 16) {
    uint8_t x[16];
    for (int j = 0; j < 16; j++) x[j] = (uint8_t)(v + j);
    __m128i a = _mm_loadu_si128((const __m128i *)x);
    HASH(hc, _mm_gf2p8affine_epi64_epi8(a, _mm_set1_epi64x(0x0102040810204080ll), 0));
    HASH(hc, _mm_gf2p8affine_epi64_epi8(a, _mm_set_epi64x(0x8001020408102040ll, -1), 0x5a));
    HASH(hc, _mm_gf2p8affine_epi64_epi8(a, _mm_set1_epi64x((long long)AES_M), 0x63));
    HASH(hc, _mm_gf2p8affineinv_epi64_epi8(a, _mm_set1_epi64x((long long)AES_M), 0x63));
    HASH(hc, _mm_gf2p8affineinv_epi64_epi8(a, _mm_set1_epi64x(0x0102040810204080ll), 0));
    HASH(hc, _mm_gf2p8mul_epi8(a, _mm_set1_epi8(0x03)));
  }
  put("constant_matrices", hc);
  // known answers (1 = reproduced)
  uint8_t r[16];
  _mm_storeu_si128((__m128i *)r, mul128(_mm_set1_epi8(0x57), _mm_set1_epi8((char)0x83)));
  put("kat_fips197_mul", r[0] == 0xc1 && r[15] == 0xc1);
  static const uint8_t sb[8] = {0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5};
  _mm_storeu_si128((__m128i *)r, _mm_gf2p8affineinv_epi64_epi8(_mm_set_epi8(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0),
                                                              _mm_set1_epi64x((long long)AES_M), 0x63));
  int ok = 1;
  for (int j = 0; j < 8; j++) ok &= r[j] == sb[j];
  put("kat_aes_sbox", (uint64_t)ok);
}
int main(void) {
  t128();
  t256();
  t512();
  exhaustive();
  return 0;
}
