---
title: What works, what is in progress, and what comes next
author: Sławek Majcher
date: 2026-12-22
time: 23:40
summary: KOVAL and SWARog in late December: four well-known projects, a silent calculation bug, a report to LLVM, and work on 32-bit computers.
tags: koval, swarog, status
---

This is a short overview of the current state. There is no release yet. Everything under "What works" is in the `main` branch. The rest is being built and may change.

## What works

- **Larger projects.** The server builds llama.cpp, whisper.cpp, zstd and OpenBLAS without changes to their source. The last two need options in the build settings. The result can also be a C or C++ library, not only a program.
- **Instruction tables.** The [Compatibility](/compat/) page lists the x86 functions for Rust, C and C++ and their state on five processors. C has 6775 of them. Depending on the processor, 62% to 65% can be used.
- **Cache measurement.** The probe can measure on the target machine how fast each level of memory is.

## A bug that reported nothing

SWARog splits wide vectors into pieces, computes each one and joins the results. With four or more pieces, the join used the wrong length. The program built and ran, but some of the numbers were wrong. One example was the addition of 32 half-precision numbers on a Core 2.

The bug is fixed. There is a new test that detects it, and the code is now checked for validity after every replacement. Such a bug is worse than a crash, because it does not show itself. This is why replacements are compared with the real instruction, and why the tests are themselves tested with deliberately broken code.

## A report to LLVM

The tests showed that LLVM's `llc` tool crashes or uses up all memory when a program for 32-bit x86 contains a function that exists only in 64-bit mode. The report is public: [llvm-project#255421](https://github.com/llvm/llvm-project/issues/255421). It is labelled `confirmed`, so the bug has been reproduced. A fix is still to come.

## In progress

- **More replacements.** Four packages are being written: SSE3, SSSE3 and AVX; 512-bit integer operations; 512-bit floating point; and instructions for neural networks and ciphers. The first and the last are written and pass their tests on their own. They are now being tested together.
- **C and C++ for 32-bit x86.** The first small program has been built in a virtual machine. Larger projects have not been tried yet.
- **BitNet on an Eee PC.** This is an attempt to run a language model on a netbook with a 900 MHz Celeron M and 1 GB of memory. It is not known yet whether it will work, or how slow it will be.

## What comes next

KOVAL Guard follows. It is meant to compare the exact versions of dependencies with public databases of known vulnerabilities. It will warn before a build, and also later, when a new vulnerability concerns something that was already built. It will not be a promise that a program is safe. After that come more projects to check and the first release, `v0.1.0`. There is no date. The full list is on the [roadmap](/roadmap/), and the code is in the [repository](https://github.com/slavek-is-hyperreal/KOVAL).
