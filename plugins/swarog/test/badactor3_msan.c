// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 3.3: a struct of __bf16 returned with one member not set, which C allows. Each member crosses an
// empty asm at the call boundary, and MemorySanitizer takes an asm operand for a use of the value: a false
// report, and the program stops. The native build prints nothing. Exit 0: no report.
struct P { __bf16 a, b; };
__attribute__((noinline)) struct P make(float x, int k) { struct P p; p.a = (__bf16)x; if (k) p.b = p.a; return p; }
int main(int c, char **v) { struct P p = make(1.5f, c > 1); return (float)p.a != 1.5f; }
