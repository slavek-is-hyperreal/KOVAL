# Stage 5B, package sse3avx: SSE3, SSSE3 (MMX registers) and AVX

Rules: `rules/sse3avx.automagicon`. Code: `lib/lower/sse3avx.inc`. Tests: `test/groups/sse3avx.sh`,
`test/sse3avx_*`, mutations 100 to 109.

A program using these runs on a Pentium M (32-bit, SSE2), any x86-64 and Core 2.

## What is lowered

| Feature | Intrinsics of LLVM | How |
|---|---|---|
| SSE3 | `addsub`, `hadd`, `hsub` (ps, pd), `ldu.dq` | shuffles and SSE2 arithmetic; an unaligned load |
| AVX | `addsub`, `hadd`, `hsub` (ps, pd, 256) | the SSE3 instructions on both halves where the target has them |
| AVX | `dp.ps.256` | two `dpps` with SSE4.1, else SSE arithmetic in the order of the instruction |
| AVX | `cvt.pd2.ps`, `cvt.pd2dq`, `cvtt.pd2dq`, `cvtt.ps2dq` (256) | two SSE2 instructions, so MXCSR is honoured as by the instruction |
| AVX | `blendv` (256), `movmsk` (256), `ldu.dq.256` | generic vector code |
| AVX | `rcp`, `rsqrt` (256) | `rcpps`, `rsqrtps` on both halves (see below) |
| AVX | `maskload`, `maskstore` (128, 256) | a test and a branch per element: an element whose mask is off is not touched |
| AVX | `vpermilvar` (ps, pd, 128, 256) | compares and and/or: no address or branch depends on the control |
| AVX | `vtest{z,c,nzc}` (ps, pd, 128, 256), `ptest{z,c,nzc}.256` | vector logic and one compare |
| AVX | `vzeroall`, `vzeroupper` | nothing: without AVX there is no upper state, and compiled code cannot see the registers |
| SSSE3, MMX registers | `pabs`, `phadd`, `phadd.sw`, `phsub`, `phsub.sw`, `pmadd.ub.sw`, `pmul.hr.sw`, `pshuf.b`, `psign`, `palignr` | SSE2 on the 64 bits; no `emms` added or removed |

## NaN and operand order

The horizontal and alternating operations return the NaN the instruction returns: of the even
element of a horizontal pair, of the first operand in `addsub`. The backend may swap the operands of
an addition or multiplication, which would swap the NaN, so the second operand is first replaced by
the first where the first is a NaN.

The same applies to `dpps`: the legacy instruction is commutable for LLVM, and in a test it was
emitted with the operands swapped. With SSE4.1 the second operand is prepared the same way. Below
SSE4.1 the sum order is the one observed on an Intel CPU (and SDE): products, pair sums with the odd
product first, then in elements 0 and 1 the low pair first and in elements 2 and 3 the high pair.
Intel documents no such order; another vendor may return another NaN. The 128-bit `dpps` lowering of
stage 2 does not follow it (documented there).

## rcp and rsqrt

`rcpps` and `rsqrtps` are approximations whose bits differ between CPU models. A native AVX build
gives the bits of the CPU it runs on; so does the lowered build: the result is `rcpps` of the target
CPU, lane by lane. It is not the bits of any other machine. Tested: the 256-bit result equals two
128-bit instructions of the same machine, bit for bit, under all MXCSR modes, and the relative error
of normal inputs is within 1.5 * 2^-12.

## MMX from LLVM 20

clang from LLVM 20 writes the `_mm_*_pi*` intrinsics of `tmmintrin.h` as SSE2 and 128-bit SSSE3
operations, which were lowered before. The MMX-register intrinsics still exist in LLVM (old bitcode,
hand-written IR) and have the same lowering; their test is `test/sse3avx_mmx.ll`.

## Refused

| Intrinsic | Why |
|---|---|
| `monitor`, `mwait` | arm and wait on a cache line, normally privileged; no user-space sequence does the same |
| `pcmpistr*` with immediate bit 7 set | reserved encoding (stage 2), unchanged |

## Limits

- MXCSR exception flags are not compared, and the lowering may raise others (elements computed and
  then dropped).
- Generic-IR intrinsics of AVX (no rule) are outside this package.
