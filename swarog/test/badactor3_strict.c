// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 3.2: with -ffp-model=strict the conversions between integers and __bf16 and the vector forms are
// llvm.experimental.constrained.sitofp, uitofp, fptosi on bfloat, which SWARog refuses; the native build of
// LLVM 23 takes them. (LLVM 18 and 19 cannot build most of them natively.) The document says that strict
// conversions are accepted.
#if CASE == 1
__bf16 f(const __bf16 *p, int n) { __bf16 s = 0; for (int i = 0; i < n; i++) s += p[i]; return s; }
#elif CASE == 2
__bf16 f(unsigned long a) { return a; }
#elif CASE == 3
int f(__bf16 a) { return a; }
#else
typedef __bf16 V __attribute__((vector_size(16)));
typedef int I __attribute__((vector_size(32)));
V f(I x) { return __builtin_convertvector(x, V); }
#endif
