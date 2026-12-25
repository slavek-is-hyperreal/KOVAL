// SPDX-License-Identifier: MIT
// Compiled with -mno-sse: no SSE instruction may appear after lowering (the
// function attributes keep -sse; the target CPU's SSE must not come back).
void add_arrays(int *restrict d, const int *restrict a, const int *restrict b, int n) {
  for (int i = 0; i < n; i++)
    d[i] = a[i] + b[i];
}
long sum(const long *p, int n) {
  long s = 0;
  for (int i = 0; i < n; i++)
    s += p[i];
  return s;
}
void zero(char *p, int n) {
  for (int i = 0; i < n; i++)
    p[i] = 0;
}
