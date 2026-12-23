# SWARog Runtime

Some instructions ask the processor for something no calculation can give: a random number, or the
number of the processor the program runs on. SWARog Runtime gets it from the operating system. The
plan with all stages is in the [roadmap](../../docs/roadmap.md#swarog-runtime). This page describes what
exists: **stage R2**, described here, and the first part of **stage R6**, AMX tiles in software
([stage6-amx.md](stage6-amx.md): tile state, loads, stores, the INT8, BF16 and FP16 products for x86-64 Linux;
a program that asks the processor or Linux is still told that there is no AMX).

| Instruction | Replacement | When |
|---|---|---|
| `RDRAND` (16, 32, 64 bit) | `getrandom(&v, size, GRND_NONBLOCK)` | by default |
| `RDSEED` (16, 32, 64 bit) | the same | opt-in `rdseed-getrandom` |
| `RDTSCP` | `getcpu()`, `lfence; rdtsc`, `getcpu()`; repeated until both numbers are equal | by default |
| `RDPID` | the processor number of `RDTSCP` where the target has it, else `getcpu()` | by default |

The functions are internal (`swarog.rt.*`), built by the pass, and call the kernel directly (`syscall`,
or `int 0x80` in 32-bit programs), so a program needs no libc for them.

## Contracts

- **`RDRAND`:** the instruction gives a random value and CF = 1, or 0 and CF = 0. Every result of the
  kernel other than a full read is the failure: the generator is not seeded yet, the kernel is older
  than 3.17, or a seccomp filter refuses the call. There is no weaker source behind it. A program
  that repeats forever until CF = 1 will not end when the call is refused for good; a filter that
  kills the process on an unknown call will kill it here.
- **`RDSEED`** promises raw entropy for seeding another generator. `getrandom` returns the output of
  the kernel's generator, which is a different promise, so the replacement must be asked for.
- **`RDTSCP`, `RDPID`:** Linux keeps `node << 12 | cpu` in `IA32_TSC_AUX`, and the replacement computes
  the same number. The time and the number belong to one processor. With the opt-in `rdtscp-lfence`
  the number is 0 and no system call is made.

## Limits

- Linux on x86-64 and i386 only; x32 and other systems get an error.
- Code built freestanding (`-ffreestanding`, `-fno-builtin`), without a red zone or with the kernel code
  model gets an error, because it may not run on top of a kernel. `#![no_std]` Rust for a Linux
  target cannot be recognised and gets the system call.
- A system call is much slower than the instruction, and `RDTSCP` makes two or more, which
  lengthens the intervals a program measures with it.
- `RDTSCP` on a CPU without SSE2 stays an error (no `lfence`; stage R3).

## Tests

Random output cannot be compared with the native instruction, so the support matrix says `untested`
for these cells ("no equivalence test"). The group `runtime` tests the contracts instead: flags and
values at `-O0` and `-O2`, two calls side by side that must differ, the share of one bits in
262,144 bits, a seccomp filter that refuses `getrandom` (CF = 0 and value 0), the processor number
against the real `RDTSCP` on every processor of the host, a 32-bit program, also position
independent, and the refusals. This shows that the plumbing is right; the quality of the numbers is
the kernel's. The node number is checked only in the generated code: the test machine has one node.

Mutations 80 (the call marked free of side effects, so two random numbers become one; checked in IR), 81 (a failure
reported as success) and 82 (the node number at bit 8) must be detected.
