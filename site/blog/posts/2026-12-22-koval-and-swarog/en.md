---
title: What KOVAL and SWARog are, and why
author: Sławek Majcher
date: 2026-12-22
time: 08:08
summary: A build server that compiles for the machine that will run the program, and a compiler pass that replaces instructions an older CPU does not have.
tags: koval, swarog
---

A released program is usually built for many computers at once, so it uses only what all of them have. A newer processor or a larger cache stays partly unused. Compiling on the target machine helps, but then that machine has to do the whole build.

## KOVAL

KOVAL is a build server. A small probe runs on the target machine and describes it: CPU features, caches, memory, storage, GPU. The server turns that profile into compiler flags, fetches the source and builds it. The build runs in its own Firecracker microVM without a network. The result goes back to the target machine. Rust projects are supported, and C and C++ with CMake, autotools or a plain Makefile. Each finished build can be signed with two post-quantum signature schemes (ML-DSA-87 and SLH-DSA), and `koval verify` checks the signatures.

One measured example is llama.cpp b13418 on an Intel Core i5-3450, run with `llama-bench -t 4` on a ternary 1.5B model. The official release binary for that CPU did about 9.1 tokens per second on the prompt and 6.5 in generation. The KOVAL build did about 21.9 and 13.3, with byte-identical output on four prompts. The gain comes mostly from a newer compiler (GCC 14.2 against 11.4), not from special CPU instructions. Details are in the [result page](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/results-llama-cpp-2026-12.md).

## SWARog

Some code has a fast path only for newer instructions, such as AVX2. On an older CPU it either crashes or falls back to slow code. SWARog is an LLVM compiler pass that takes such code and replaces each missing instruction with a sequence the CPU can run. The project's source stays as it is. Where SWARog has no replacement, it stops with an error. KOVAL can use it for C, C++ and Rust builds that do not fit the target CPU.

A replacement is tested against the real instruction. The same test program runs once with the original instructions under Intel's emulator (SDE) and once in the version for the older CPU, and the outputs must match. This is done with LLVM 18, 19 and 23.

An example is BitNet b1.58 2B-4T, Microsoft's language model with weights of 1.58 bits, on an Intel Core i5-3450 from 2012. That CPU has AVX but not AVX2. The ordinary build of Microsoft's program started, but printed only question marks. Built with clang and SWARog, without changes to the project's source, it gave the same text on four prompts as the AVX2 build under Intel's emulator. With exact arithmetic it generates about 2 tokens per second. An optional mode, `fma-unfused`, reaches about 11, but it rounds twice instead of once, so its results can differ slightly. Details are in the [BitNet result page](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/results-bitnet-2026-12.md).

There was also a run on real old hardware, a 900 MHz Celeron M of the Pentium M family, without SSE3. It ran 84 test binaries (28 programs, each built with three LLVM versions) and all gave byte-identical results to the ones recorded under the emulator. That run was done on 20 December with an earlier state of the code, and it did not measure speed.

## Limits and status

SWARog handles x86 only. AVX-512 is covered partly. It cannot see hand-written assembly, and the replaced code is often slower than the original instruction.

KOVAL has no release yet and is not offered as a public service. The source is in the [repository](https://github.com/slavek-is-hyperreal/KOVAL) under the MIT licence. New work lands in the `dev` branch first.
