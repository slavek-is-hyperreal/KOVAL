# Cache Parameters Convention, version 1 (CPC-1)

Status: **Draft 2** (2026-12-22; Draft 1: 2026-12-21). Licence of this text and the reference code: MIT OR Apache-2.0.

**Goal:** the author of a program does not adapt it to hundreds of processors and disks, and keeps no tables of them in the code. The probe
measures the target, the library computes a good plan when the program is built, and the program corrects it while it works. The plan covers
the whole path of the data: disk, RAM, L3, L2, L1.

Knowing the size of a cache does not make a program faster. Working in pieces that fit it does. Draft 2 therefore has three parts that
work together, and each one is useful alone:

| Part | What it gives | Sections | State |
|---|---|---|---|
| **A. Values** | sizes of the target's caches at build time, with safe defaults | 1 to 8 | works (C, C++, Rust); unchanged from Draft 1 |
| **B. Loops** | ready loops that cut the work into pieces, so that the author needs no knowledge of caches | 9 | designed, not built |
| **C. Measurement** | the plan is measured on the target instead of guessed: once by the provider, then checked by the program | 10 to 12 | designed, not built (the probe already measures piece sizes; nothing passes them to a build) |

Everything written for Draft 1 stays valid, and `CACHEPARAMS_VERSION` stays 1, because no existing name changed its meaning.

Words: **provider** = a tool that knows the cache layout (a build service, an installer, a person). **Consumer** = a program or library that reads the values at build time.

## 1. Principles
1. All values are plain **decimal integers**, in **bytes** or counts. No suffixes (`32K` is an error).
2. Names are uppercase ASCII with the prefix `CACHEPARAMS_`. One name has one meaning, forever.
3. **Unset or `0` means unknown.** Unknown never breaks a build. **Empty or non-decimal is an error**, so garbage never passes silently.
4. Values are **per core** (what one core sees), not machine totals.
5. Providers set values. Consumers read them. **Consumers never require them.**
6. Values affect **speed only**. They must never change correctness, a public ABI, or an on-disk or wire format.

## 2. Values
| Name | Meaning | Default when unknown |
|---|---|---|
| `CACHEPARAMS_VERSION` | Convention version the provider used | 1 |
| `CACHEPARAMS_LINE_BYTES` | L1D coherency line, power of two, at least 16 | 64 |
| `CACHEPARAMS_PAD_BYTES` | Best distance against false sharing, multiple of `LINE_BYTES`, at least `LINE_BYTES` | `LINE_BYTES` |
| `CACHEPARAMS_L1D_BYTES`, `_L2_BYTES`, `_L3_BYTES` | Size of **one instance** of that cache | 32768, 262144, 2097152 |
| `CACHEPARAMS_L1D_WAYS`, `_L2_WAYS`, `_L3_WAYS` | Associativity | 8, 8, 16 |
| `CACHEPARAMS_L1D_SHARERS`, `_L2_SHARERS`, `_L3_SHARERS` | Logical CPUs that share one instance | 1, 1, 1 |

That is 12 inputs. Per-thread share = `BYTES / SHARERS`. Treat `L3_BYTES` as "up to" (victim or non-inclusive L3 may not hold your data).
`CACHEPARAMS_MEASURED` is **derived** by the consumer library, never set by a provider: 1 if `L1D_BYTES` is non-zero, else 0. Libraries may then choose constants (1) or their own run-time detection (0).
A consumer must accept an unknown name or a missing value without failing. A malformed value of a name it knows is an error. A value that breaks a rule of section 2 (line not a power of two, pad not a multiple of line) is an error. Consumers may accept hex or octal that their language reads natively, but providers must write plain decimal.

## 3. Hybrid CPUs and shared caches
A provider reports values safe for **every core class the program may run on**: the **minimum** for sizes and ways, the **maximum** for `LINE_BYTES`, `PAD_BYTES` and `SHARERS`. A provider that pins the program to one core class may report that class instead.

## 4. How providers supply values
1. **Environment variables** with the exact names (Rust and any build script read them directly).
2. **`-D` macros** (`-DCACHEPARAMS_L1D_BYTES=49152`) for C and C++, through a compiler wrapper (`CC`/`CXX`) or `CPPFLAGS`/`CFLAGS`. A wrapper is the robust choice.
3. Providers may also map the values to compiler options (GCC `--param l1-cache-size=<KiB>`, Polly `-polly-target-*-cache-level-size=<bytes>`). The unit conversion is the provider's job. Files and other formats are provider details, not part of CPC-1.

## 5. What a plain build does
With nothing set, a consumer uses the defaults above, `MEASURED = 0`, and builds exactly as before. No option of cargo, cmake or make is needed.

## 6. Versioning
`CACHEPARAMS_VERSION` is one integer. It changes **only when the meaning of an existing name changes**. New names do **not** change it: consumers ignore names they do not know. Names are **never reused** with a new meaning. A consumer that sees a newer `VERSION` must not stop the build; it may warn and should use only names it knows.

## 7. Reproducibility and cache keys
The values are build inputs, like compiler flags: same source, toolchain and `CACHEPARAMS_*` set give the same binary. Consumers must not embed a measurement of the build host, and must not add time, host name or randomness. Build caches should key on the sorted `NAME=value` pairs actually given (unknown omitted, defaults not filled), so machines with the same cache layout share artifacts. Tools whose own caches ignore changed flags (plain make, cmake in the same directory) need a fresh build directory per parameter set. Programs should be able to print a summary of the values they were built with, e.g. `cacheparams/1;line=64;pad=64;l1d=32768;...;measured=0`.

## 8. Rules for use
- Apply the values to the **whole build tree**, never in installed headers: in C++ two translation units built with different values can give a type two layouts (ODR).
- Values describe the machine the program is **built for**, not the build host. A binary built for one cache layout is correct but may be slower on another.
- Do not put the values into a public ABI, a file format, shared memory or FFI layouts.

## 9. Loops (part B, planned)
The library offers the same loops in C, C++ and Rust. The caller writes what to do with one piece; the library decides how large it is.

| Loop | For | Piece |
|---|---|---|
| `blocks(n, item_bytes)` | filters, scans, sieves: several steps over the same data | a range `[from, to)` of about one piece size |
| `partitions(rows, row_bytes)` | join, group-by, sorting: random access inside a part | the number of parts, a power of two, limited so that splitting stays cheap |
| `tiles(rows, cols, item_bytes)` | transposition, images, matrix work | a rectangle |
| `passes(n, steps, reach)` | many passes over a grid or a signal | a piece carried through all steps |

Rules:
1. **The piece size never changes the result.** A loop whose result depends on the order of floating-point additions must use a fixed piece size (`fixed(bytes)`), which is then part of the program and not of the machine.
2. A piece always holds at least one item, and every item is visited exactly once.
3. With nothing known the loops work with the default of section 10. They never fail because a value is missing.
4. The loops add no threads. With several threads each one uses the share of its core (`BYTES / SHARERS`).

## 10. Piece sizes per kind of job (part C, planned)
A provider may measure the best piece size on the target and pass it with these names, by the same means as in section 4:

| Name | Kind of job |
|---|---|
| `CACHEPARAMS_JOB_SEQ_BYTES` | several steps over one piece, read in order |
| `CACHEPARAMS_JOB_RANDOM_BYTES` | random access inside one piece |

The first known value counts: (1) the job value; (2) `L1D_BYTES / L1D_SHARERS`; (3) 32768. Consumers of Draft 1 ignore the new names (section 2).
The default is small on purpose: in our measurements a piece that is too small costs a few percent and a piece that is too large up to half of the gain.
More kinds of job are added only with a measurement that shows that the existing ones do not fit.

## 11. Tuning while the program works (part C, planned)
1. **Warm start:** the program begins with the value of section 10 and tries only half and double of it on real pieces. If neither is clearly faster, the search ends.
2. **Cold start:** without a measured value, or on another CPU model than the one measured, it tries the sizes from 8 KB to 1 MB.
3. The pieces used for trying are part of the work; nothing is computed twice.
4. Tuning is off for loops that handle secrets, because the time of a piece would steer the program, and in `fixed` loops. A program can switch it off as a whole, for example for repeatable measurements.
5. Tuning happens at run time and leaves the binary unchanged, so section 7 still holds. The measured values given by a provider are build inputs like all others.

## 12. The whole path of the data (planned)
A program is as fast as the narrowest place on the way from the disk to the core. For each level the provider measures the transfer unit, the
size and the bandwidth, for one core and for all cores together. Disk, RAM and L3 are shared by the cores; L1 and L2 usually are not.

1. **Estimate:** the time of a piece is the larger of the calculation and, for each level, the bytes moved divided by the bandwidth that is left for one core.
2. **Plan:** from this follow the limiting level, the start value for the piece, how many steps to do on a piece before the next one, and the number of cores beyond which more bring nothing.
3. **The estimate proposes, the measurement decides.** Hardware prefetching, other programs and shared caches are not in the estimate; section 11 corrects it.
4. For data larger than RAM a loop `stream` reads the next large part while the last one is being worked on.

What stays with the author: to write the work so that it can be done in pieces, to choose the loop, and to say what one item touches. A program
limited by its calculation gains nothing here, and the plan should say so.

## 13. When this becomes stable
Measured on at least three CPUs, one of them with an L1 data cache other than 32 KB, results published with the losing cases:
- tuned loops are at most 5% slower than the best size of a full sweep, and never more than 2% slower than the plain loop;
- a start value four times too large is corrected;
- if a fixed 32 KB is as good everywhere, parts A and C are reduced to that advice.

Reference implementations: `c/cacheparams.h` (C and C++) and `rust/` (crate `cacheparams`). Conformance: `test.sh`.
