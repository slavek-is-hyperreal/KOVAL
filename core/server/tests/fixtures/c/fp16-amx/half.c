// SPDX-License-Identifier: 0BSD
#include <immintrin.h>
// r = (a * b + c) / d with one rounding for the product and the sum
void half_kernel(const unsigned short *a, const unsigned short *b, const unsigned short *c, const unsigned short *d, unsigned short *r) {
  __m512h s = _mm512_fmadd_ph(_mm512_loadu_ph(a), _mm512_loadu_ph(b), _mm512_loadu_ph(c));
  _mm512_storeu_ph(r, _mm512_div_ph(s, _mm512_loadu_ph(d)));
}
