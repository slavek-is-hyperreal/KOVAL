// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 4.2: half results that are left to a library function (__truncsfhf2, __truncdfhf2) do not follow
// MXCSR.RC where that function does not: libgcc on i386 reads the x87 control word, compiler-rt rounds to nearest.
//  * -frounding-math, -ffp-model=strict: clang writes _mm_add_ph and the other current-direction forms as
//    llvm.experimental.constrained.*, which no rule takes (target without F16C);
//  * a cast from double to half in C, with any flags and on every target below AVX512-FP16.
// The library also ignores MXCSR.DAZ, on x86-64 too: a denormal double rounded up gives 0x0001 instead of 0.
// The native build has one instruction for each, under MXCSR.RC. Exit 0: rounded up as MXCSR says.
#ifdef SWAROG_NOLIBC
#define __MM_MALLOC_H
#endif
#include <immintrin.h>
int printf(const char *, ...);
#define NI __attribute__((noinline))
typedef unsigned short u16;
static u16 low(__m128h v) { return (u16)_mm_cvtsi128_si32(_mm_castph_si128(v)); }
NI static __m128h add(__m128h a, __m128h b) { return _mm_add_ph(a, b); }
NI static __m128h mul(__m128h a, __m128h b) { return _mm_mul_ph(a, b); }
NI static __m128h from_int(__m128i a) { return _mm_cvtepi32_ph(a); }
NI static _Float16 cast(double x) { return (_Float16)x; }
int main(void) {
  volatile double third = 1.0 / 3, tiniest = 0x1p-1074;
  __m128h one = _mm_set1_ph(1.0f16), tiny = _mm_set1_ph(0x1p-20f16), odd = _mm_castsi128_ph(_mm_set1_epi16(0x3c01));
  __m128i big = _mm_set1_epi32(2049);
  __asm__("" : "+x"(big));
  _MM_SET_ROUNDING_MODE(_MM_ROUND_UP);
  __m128h r[5] = {add(one, tiny), mul(odd, odd), from_int(big), _mm_set_sh(cast(third))};
  _mm_setcsr(_mm_getcsr() | 0x40);
  r[4] = _mm_set_sh(cast(tiniest));
  _mm_setcsr(0x1f80);
  static const u16 want[5] = {0x3c01, 0x3c03, 0x6801, 0x3556, 0};
  static const char *const name[5] = {"_mm_add_ph", "_mm_mul_ph", "_mm_cvtepi32_ph", "(_Float16)double", "(_Float16)denormal double under DAZ"};
  int bad = 0;
  for (int i = 0; i < 5; i++)
    if (low(r[i]) != want[i]) printf("%s rounding up: got %04x, expected %04x\n", name[i], low(r[i]), want[i]), bad++;
  printf("wrong: %d\n", bad);
  return bad != 0;
}
