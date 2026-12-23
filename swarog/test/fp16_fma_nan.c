/* 0 * infinity + NaN in AVX512-FP16 (and, for comparison, in FMA3 single precision).
   Build:  gcc -O1 -mavx512fp16 -mavx512vl -mfma fp16_fma_nan.c -o fp16_fma_nan
   Run it on a processor with AVX512-FP16, and with:  sde64 -spr -- ./fp16_fma_nan */
#include <immintrin.h>
#include <stdio.h>
#include <string.h>
static unsigned ph(unsigned short a, unsigned short b, unsigned short c) {
  volatile unsigned short va = a, vb = b, vc = c;
  __m128i r = _mm_castph_si128(_mm_fmadd_ph(_mm_castsi128_ph(_mm_set1_epi16(va)), _mm_castsi128_ph(_mm_set1_epi16(vb)), _mm_castsi128_ph(_mm_set1_epi16(vc))));
  return (unsigned)_mm_extract_epi16(r, 0);
}
static unsigned sh(unsigned short a, unsigned short b, unsigned short c) {
  volatile unsigned short va = a, vb = b, vc = c;
  __m128i r = _mm_castph_si128(_mm_fmadd_sh(_mm_castsi128_ph(_mm_set1_epi16(va)), _mm_castsi128_ph(_mm_set1_epi16(vb)), _mm_castsi128_ph(_mm_set1_epi16(vc))));
  return (unsigned)_mm_extract_epi16(r, 0);
}
static unsigned ps(unsigned a, unsigned b, unsigned c) {
  volatile unsigned va = a, vb = b, vc = c;
  __m128i r = _mm_castps_si128(_mm_fmadd_ps(_mm_castsi128_ps(_mm_set1_epi32(va)), _mm_castsi128_ps(_mm_set1_epi32(vb)), _mm_castsi128_ps(_mm_set1_epi32(vc))));
  return (unsigned)_mm_cvtsi128_si32(r);
}
int main(void) {
  printf("FP16   packed  0 * inf + 7e11 (QNaN) = %04x\n", ph(0x0000, 0x7C00, 0x7E11));
  printf("FP16   packed  inf * 0 + 7e11 (QNaN) = %04x\n", ph(0x7C00, 0x0000, 0x7E11));
  printf("FP16   packed  0 * inf + 7c33 (SNaN) = %04x\n", ph(0x0000, 0x7C00, 0x7C33));
  printf("FP16   scalar  0 * inf + 7e11 (QNaN) = %04x\n", sh(0x0000, 0x7C00, 0x7E11));
  printf("FP16   packed  0 * inf + 1.0         = %04x\n", ph(0x0000, 0x7C00, 0x3C00));
  printf("single packed  0 * inf + 7fc00011    = %08x\n", ps(0, 0x7F800000, 0x7FC00011));
  return 0;
}
