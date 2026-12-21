# Cache Parameters Convention, version 1 (CPC-1)

Status: Draft 1 (2026-12-21). Licence of this text and the reference code: MIT OR Apache-2.0.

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

Reference implementations: `c/cacheparams.h` (C and C++) and `rust/` (crate `cacheparams`). Conformance: `test.sh`.
