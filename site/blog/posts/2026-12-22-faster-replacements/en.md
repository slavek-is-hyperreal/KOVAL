---
title: Five faster replacements for missing instructions
author: Sławek Majcher
date: 2026-12-22
time: 12:00
summary: SWARog's replacements were correct but some were slow. What got faster, how it was checked, and why exact BitNet did not speed up.
tags: swarog, performance
---

SWARog replaces instructions that a CPU lacks. The first goal was the same bits as the real instruction. Some of those replacements were slow, so five of them were rewritten. Steps 1 and 2 are in the `main` branch. Steps 3 to 5 are in `dev`. None of this is in a release, because there is no release yet.

## The five steps

1. Rounding and half-precision conversions no longer call library functions on CPUs without SSE4.1 or F16C. They are done inline with SSE2.
2. Half to float became one multiplication: 5.7 ns down to 4.5 ns for 8 values. Two other 256-bit operations became two SSE2 instructions each.
3. `vpermd` and `vpermps` on AVX-only CPUs: nine instructions instead of a trip through the stack.
4. `pclmulqdq`, used in cryptography, without the PCLMUL extension: ordinary integer multiplications instead of a 64-step loop, with no branches or tables, following a method from the BearSSL library.
5. Fused multiply-add on floats: a short path for almost all inputs, the slow exact path only in rare cases.

All times come from one Ivy Bridge i5-3450 with LLVM 19. The rows for Core 2 are code built for that CPU and run on the i5, not measurements of a real Core 2.

| Operation, ns per instruction | Built for | Before | After |
|---|---|---|---|
| `vpermd`, 256 bit | Ivy Bridge | 3.72 | 1.91 |
| `psadbw`, 256 bit | Core 2 | 6.16 | 0.97 |
| `pclmulqdq`, independent products | Core 2 | 90.5 | 21.4 |
| float fused multiply-add, 256 bit | Core 2 | 27.3 | 12.8 |

The new multiply-add has a worst case: when every result is a denormal number, it can be up to 7% slower than before.

## How exactness is checked

Test programs run each replacement and the real instruction on the same data and compare the bits. Where the input space is small enough, every case is tried: all 65,536 half values in 8 floating-point modes, and all index patterns of `vpermd`. Deliberately broken versions must make the tests fail.

There are limits. Exception flags are not reproduced. The multiply-add is exact in the default rounding mode, round to nearest; other rounding modes and the denormals-are-zero setting are not covered.

## Where nothing got faster

The test case was Microsoft's BitNet b1.58 2B-4T model, generating 32 tokens, five alternating rounds.

| Build, tokens per second (median) | Before | After |
|---|---|---|
| exact fused multiply-add | 1.92 (1.85 to 1.93) | 1.88 (1.86 to 1.90) |
| `fma-unfused` option | 10.62 (10.32 to 11.71) | 12.39 (11.43 to 12.52) |

The gain in the second row does not come from the multiply-add work. It comes from the 256-bit `pmaddwd` change in step 2.

The `fma-unfused` option rounds twice instead of once, so its results are not the same as on a CPU with that instruction. It has to be switched on by hand. With exact arithmetic the model did not get faster, although the changed functions are 1.6 to 1.7 times faster when measured alone. The reason is not known yet.

Full tables are in [fast-lowerings.md](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/swarog/docs/fast-lowerings.md).
