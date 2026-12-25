// SPDX-License-Identifier: MIT
// Mitigation-mode code: indirect call and indirect jump (retpoline / LVI-CFI /
// SLS hardening apply), plus a vectorizable loop.
#define F(N) __attribute__((noinline)) int f##N(int x) { return x * (N + 3) + 1; }
F(0) F(1) F(2) F(3) F(4) F(5)
int (*fp)(int);
int call_indirect(int x) { return fp(x) + 1; }
int jump_table(int x) {
  switch (x) {
  case 0: return f0(x);
  case 1: return f1(x);
  case 2: return f2(x);
  case 3: return f3(x);
  case 4: return f4(x);
  default: return f5(x);
  }
}
void add_arrays(int *restrict d, const int *restrict a, const int *restrict b, int n) {
  for (int i = 0; i < n; i++)
    d[i] = a[i] + b[i];
}
