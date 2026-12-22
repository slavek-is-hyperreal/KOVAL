# Experiment: SWARog Emu64, 64-bit x86 code on a 32-bit CPU

Status: experiment, started 2026-12-22 on the owner's idea. Runs beside the main work on the branch `emu64`; nothing in a
release depends on it. Goal: go from step 1 to step 3.

**Order since the research of 2026-12-22 (owner):** 1, then 3A, 3B, 1b, and 2 last. Step 3 does not need step 2: in machine
code a pointer already is a 64-bit integer. Changing the pointer size in LLVM IR (step 2) crashes or miscompiles today.

## Steps

Each step ends with a measurement and a decision to go on or to stop.

| Step | What | Works when |
|---|---|---|
| **1. Single operations** | Operations that exist only in 64-bit mode, computed on register pairs in a 32-bit program: 64-bit random numbers (two of 32 bits), CRC-32C of 64 bits (two steps), conversions between floating point and 64-bit integers, 64-bit atomic operations through `cmpxchg8b`. Today SWARog refuses them there. | bit-exact on i386 for Pentium M, compared with 64-bit hardware |
| **1b. Memory windows** | A small runtime that lets a 32-bit program work on data larger than its address space: 64-bit addresses, a few mapped windows, the window looked up once per block and not per access. | a checksum over a 6 GB file in a 32-bit program is at most 10% slower than a plain 32-bit program that uses `read()`; the comparison with 64-bit mode is reported apart, because it also contains the cost of register pairs |
| **2. Whole programs from source** | Source that assumes 8-byte pointers, built for 32-bit x86: pointers stay 8 bytes in memory, addresses use the low half or a window. Needs a change of the data layout in LLVM IR and translation at every call to the system and to libraries. | a small real program that assumes `sizeof(void *) == 8` passes its own tests |
| **3A. An existing emulator** | [Blink](https://github.com/jart/blink) (ISC), an x86-64 emulator for user programs, built for i386: the baseline and the fallback. | one 64-bit command-line program gives the right output, however slowly |
| **3B. Finished 64-bit programs, translated** | An x86-64 Linux binary without source: machine code to LLVM IR with [remill](https://github.com/lifting-bits/remill) (Apache-2.0), then 32-bit code. Translated on a strong machine, run on the old one. | no difference from a 64-bit CPU; then a hot function at least 3 times faster than in Blink, otherwise stop |

## What is known to be hard

- A 32-bit process has at most 4 GB of addresses, and physical memory does not grow. Windows help with large files, not with
  programs that touch all their data at random.
- x86-64 has 16 general and 16 vector registers, 32-bit x86 has 8 of each: more values live in memory. A slowdown is certain;
  its size is to be measured.
- Step 3: indirect jumps, code made at run time, signals, threads and the exact flags. QEMU's user mode is the reference for
  correctness and speed. Its code is GPL and is not copied here.
- Step 2: every structure shared with the C library or the kernel has another layout on 32 bits.

## Keeping the branch current

- `emu64` starts from the current SWARog work and merges `dev` regularly: after each larger SWARog merge, and at least once a
  week while it is worked on. It never changes shared code to suit itself; what both need goes to `dev` first.
- A finished part that is useful alone (step 1 above all) goes to `dev` as an ordinary, tested SWARog feature.
- Before a step starts: look for existing work with a permissive licence, so that nothing is built twice.
