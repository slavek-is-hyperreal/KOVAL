// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Finding 2.6: ordinary C on __bf16 that the native build takes and SWARog refuses ("cannot lower ... on bfloat").
// One case per value of CASE.
#if CASE == 1 // __builtin_constant_p, in many library macros
int f(__bf16 a) { return __builtin_constant_p(a) ? 1 : 2; }
#elif CASE == 2 // atomicrmw xchg (LLVM 23), fadd
__bf16 f(__bf16 *p, __bf16 a) { __bf16 o; __atomic_exchange(p, &a, &o, 5); return o; }
#elif CASE == 3
__bf16 f(__bf16 *p, __bf16 a) { return __atomic_fetch_add(p, a, 5); }
#elif CASE == 4 // with -ffp-model=strict: llvm.experimental.constrained.*
__bf16 f(__bf16 a, float b) { return (__bf16)((float)a + b); }
#elif CASE == 5 // from long double (native LLVM 18 cannot either)
__bf16 f(long double a) { return (__bf16)a; }
#endif
