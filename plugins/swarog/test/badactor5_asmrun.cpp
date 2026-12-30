// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 5.14: a vector of half as an operand of inline asm that ends a block (an invoke, asm goto).
// This one runs: values on both edges, joined values, an invoke with a second output. Exit 0: right.
#include <immintrin.h>
extern "C" int printf(const char *, ...);
#define NI __attribute__((noinline))
struct Two { __m128h a, b; };
static int lo(__m128h v) { return _mm_cvtsi128_si32(_mm_castph_si128(v)); }
static __m128h mk(int k) { return _mm_castsi128_ph(_mm_set1_epi32(k)); }
NI Two both(__m128h v, __m128h w, int j, int *p) { // out: r = v, q = w; jumps when j is not 0
  __m128h r, q; asm goto("movaps %3,%0; movaps %4,%1; testl %5,%5; jnz %l6" : "=&x"(r), "=&x"(q), "=m"(*p) : "x"(v), "x"(w), "r"(j) : "cc" : away);
  return {r, q};
away: return {q, r}; }
NI __m128h next(__m128h v, int j) { __m128h r; asm goto("movaps %1,%0; testl %2,%2; jnz %l3" : "=&x"(r) : "x"(v), "r"(j) : "cc" : on); on: return r; }
NI __m128h phi(__m128h v, __m128h w, int j) { __m128h r, q; asm goto("movaps %2,%0; movaps %3,%1; testl %4,%4; jnz %l5" : "=&x"(r), "=&x"(q) : "x"(v), "x"(w), "r"(j) : "cc" : on);
  { __m128h t = r; r = q; q = t; } on: return _mm_castsi128_ph(_mm_sub_epi32(_mm_castph_si128(r), _mm_slli_epi32(_mm_castph_si128(q), 4))); }
void g(int); void g(int) {}
NI __m128h inv(__m128h v, int *n) { int k = 0; __m128h r = v; try { asm("movl $3,%1; paddd %0,%0" : "+x"(r), "=r"(k) : : "unwind"); } catch (...) { g(2); } *n = k; return r; }
NI int st(__m128h v) { __m128h r; asm("movaps %1,%0" : "=xm"(r) : "x"(v)); return lo(r); }
int main() {
  int p, bad = 0; auto is = [&](const char *n, int a, int b) { if (a != b) printf("%s: %x, expected %x\n", n, a, b), bad++; };
  Two t = both(mk(5), mk(7), 0, &p); is("both", lo(t.a), 5), is("both", lo(t.b), 7);
  t = both(mk(5), mk(7), 1, &p); is("both jumped", lo(t.a), 7), is("both jumped", lo(t.b), 5);
  is("next", lo(next(mk(9), 0)), 9), is("next jumped", lo(next(mk(9), 1)), 9);
  is("phi", lo(phi(mk(5), mk(7), 0)), 7 - 0x50), is("phi jumped", lo(phi(mk(5), mk(7), 1)), 5 - 0x70);
  int n; is("invoke", lo(inv(mk(4), &n)), 8), is("invoke n", n, 3); is("memory", st(mk(6)), 6);
  printf("wrong: %d\n", bad); return bad != 0; }
