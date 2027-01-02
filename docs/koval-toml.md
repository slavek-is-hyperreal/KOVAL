# koval.toml Reference Guide

**Target Audience:** Developer adding Koval support to their Rust or C/C++ project (C/C++ specifics are in [C and C++ projects](#c-and-c-projects)).

Welcome! This guide explains how to add Koval optimization rules to your project. By placing a `koval.toml` file in your repository, you allow Koval's compilation coordinator to automatically match client hardware profiles against specific compilation criteria and apply customized compiler configurations.

---

## 1. File Placement

The `koval.toml` file must be placed in the **root directory** of your cargo repository, directly next to your project's `Cargo.toml` file.

```text
my_computation_engine/
├── Cargo.toml
├── build.rs
├── koval.toml          <-- Add this file here!
└── src/
    └── main.rs
```

The project does not have to ship the file: whoever builds may bring one as a
[recipe](#recipes-a-kovaltoml-from-the-person-who-builds).

---

## 2. Configuration Schema

A `koval.toml` file is composed of an array of tables named `[[rules]]`. Each rule acts as a conditional matching layer: if the target machine meets all the hardware requirements specified in a rule, the rule's associated compiler actions (`rustflags`, `env` and `features`, or the C/C++ fields below) are collected and applied.

### Hardware Match Criteria (Conditional Fields)
All specified criteria in a single rule must be met for the rule to apply (logical AND).

In `[c]` an unknown key, a subtable included, is refused, and the error names the nearest known key. In `[[rules]]` and `[defaults]` an unknown key is ignored, not refused. Check the spelling: a rule whose only condition is misspelled has no condition and applies to every profile.

| Field Name | Type | Description |
|---|---|---|
| `cpu_flags` | Array of Strings | Required CPU flags (e.g. `["avx2", "aes"]`), compared exactly with the names in the profile, which are the kernel's (`sse4_1`, not `sse4.1`). |
| `min_cores` | Integer | Minimum logical CPU cores required. |
| `min_memory_gb` | Float | Minimum target physical memory capacity in GiB. |
| `min_memory_bandwidth` | Float | Minimum target RAM memory bandwidth in MiB/s. |
| `require_io_uring` | Boolean | Whether target kernel must support `io_uring`. |
| `require_o_direct` | Boolean | Whether target file system must support aligned `O_DIRECT`. |
| `min_storage_read_mbs` | Float | Minimum physical storage read throughput in MiB/s. |
| `min_gpu_vram_gb` | Float | Minimum dedicated VRAM capacity of at least one target GPU in GiB. |
| `min_gpu_shared_memory_kb` | Integer | Minimum compute shared memory / LDS per workgroup in Kilobytes (e.g. `32`, `64`). |
| `gpu_subgroup_size` | Integer | Required SIMD wave/subgroup width (e.g. `32` for Wave32, `64` for Wave64 on AMD GCN). |
| `require_gpu_features` | Array of Strings | Required Vulkan hardware features (e.g. `["shader_int64", "buffer_int64_atomics", "shared_int64_atomics", "vulkan_memory_model", "timeline_semaphores", "buffer_device_address"]`), or `subgroup_<operation>` for a supported subgroup operation. An unknown name never matches. |
| `require_gpu_driver` | String | Case-insensitive substring match in the Vulkan driver name or driver info (e.g. `"radv"`, `"amdvlk"`, `"nvidia"`). |
| `min_cpu_base_freq_mhz` | Integer | Minimum base CPU frequency in MHz. |
| `min_cpu_max_freq_mhz` | Integer | Minimum turbo/maximum CPU frequency in MHz. |
| `min_numa_nodes` | Integer | Minimum number of detected NUMA nodes. |
| `require_cache_line_size` | Integer | Target CPU cache line size in bytes (typically `64` or `128`). |

### Compilation Actions (Output Fields)
If all conditions in the rule match, these actions are collected.

| Field Name | Type | Description |
|---|---|---|
| `rustflags` | Array of Strings | Compiler flags passed as space-separated tokens in the `RUSTFLAGS` environment variable. |
| `env` | Table (Key-Value) | Custom system environment variables injected into the compiler execution shell. |
| `features` | Array of Strings | Cargo feature flags enabled during compilation (passed to `--features`). |

### Default hardware rules

A project does not need a `koval.toml` to benefit from the target machine. The server derives CPU features from the hardware profile of the job and passes them to the compiler as one explicit list, for example for an Ivy Bridge CPU (AVX, no AVX2):

```
RUSTFLAGS="-C target-feature=+sse3,+ssse3,+sse4.1,+sse4.2,+popcnt,+avx,+f16c,+aes,+pclmulqdq"
```

- **What is applied.** Only features that the probe reports and that are on an allow-list: sse3, ssse3, sse4.1, sse4.2, popcnt, avx, avx2, fma, f16c, bmi1, bmi2, lzcnt, movbe, aes, pclmulqdq, sha, avx512f/bw/cd/dq/vl on x86; neon, crc, aes, sha2, dotprod on aarch64. Unknown flags are ignored, and a feature whose prerequisite is missing (for example `avx2` without `avx`) is dropped. `-C target-cpu=native` is never used, because the build host is not the target machine.
- **Architecture.** The profile's architecture is inferred from its flags and must match the job's `target` triple (a job without `target` is built for the build host's architecture). Building `aarch64-unknown-linux-gnu` from an x86 profile gets no default flags.
- **The project's own cargo configuration.** cargo takes flags from one place only. When KOVAL gives any, `rustflags` in the project's `.cargo/config.toml` have no effect; when it gives none (`hardware = false` or a target of another architecture, and no rule with `rustflags`), cargo uses those of the project. `koval plan` says in `warnings` which of the two it is.
- **Order.** The defaults come first and the project's own `rustflags` rules are appended after them, so the project's flags win.
- **Opt out.** Add this to `koval.toml` to build without the defaults:

```toml
[defaults]
hardware = false
```

- **Determinism.** The defaults never change numeric results. Rust does not fuse `a * b + c` into an FMA unless the code calls `mul_add`, and LLVM does not reassociate floating point without fast-math flags, so enabling `fma`, `avx2` or `avx512*` changes speed only. The defaults are part of the effective `RUSTFLAGS`, so they are part of the build cache key: the same commit built for a different CPU is a different artifact.

### Environment Variable Security & Blocklist
For operational safety, the build engine ignores (with a warning in the log) any attempt in `env` to set these variables. Names are compared case-insensitively. The build itself runs in a microVM that does not see the server's environment, so this is defence in depth: it keeps a project from redirecting which compiler, linker or libraries the guest toolchain runs.
- `PATH`, every `LD_*` variable (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `LD_AUDIT`, ...), and what else decides which tools run: `AS`, `COMPILER_PATH`, `GCC_EXEC_PREFIX`, `CCC_OVERRIDE_OPTIONS`, `BASH_ENV`, `SHELLOPTS`, `BASHOPTS`, `IFS`. `CC` and `CXX` may be set.
- `OUT`, where the build scripts leave the result, and make's own settings (`MAKEFLAGS`, `GNUMAKEFLAGS`, `MFLAGS`, `MAKEFILES`, `MAKEOVERRIDES`): use `[c] make_args`.
- In C/C++ builds `CFLAGS`, `CXXFLAGS` and `LDFLAGS`: use `cflags`, `cxxflags` and `ldflags` of the rule. In Rust builds they are passed on to build scripts.
- Toolchain selection and flags: `RUSTC`, `RUSTDOC`, `RUSTFLAGS`, `RUSTDOCFLAGS`, every `RUSTC_*` and `RUSTDOC_*` (including `RUSTC_BOOTSTRAP` and `RUSTC_WRAPPER`), and every `CARGO_*` except `CARGO_BUILD_JOBS` and `CARGO_PROFILE_*` profile settings (per-profile `*_RUSTFLAGS` stay blocked). Compiler flags come from `[[rules]]` `rustflags` and the hardware defaults.
- Server settings and secrets: `KOVAL_DB`, `KOVAL_OIDC_ISSUER`, `KOVAL_PORT`, `KOVAL_BIND`, `KOVAL_PUBLIC_URL`, `KOVAL_PANEL_URL`, `KOVAL_RATE_LIMIT`, `KOVAL_QUEUE_CAPACITY`, `KOVAL_MAX_CONCURRENT_BUILDS`, `KOVAL_MAX_CONCURRENT_PLANS`, `KOVAL_PLAN_TIMEOUT_SECS`, `KOVAL_BUILD_TIMEOUT_SECS`, `KOVAL_FETCH_TIMEOUT_SECS`, `KOVAL_ARTIFACTS_DIR`, `KOVAL_SANDBOX`, `KOVAL_JAIL_HELPER`, `KOVAL_AUTH_MODE`, `KOVAL_FETCH_SYSROOT`, `KOVAL_LLVM_PROFDATA`, `KOVAL_DATA_DIR`, and every name starting with `KOVAL_WEBHOOK_`, `KOVAL_OIDC_`, `KOVAL_FC_` or `KOVAL_TEST_`.
- SWARog's settings: every `SWAROG_*` name (target, opt-ins, report) and `KOVAL_SWAROG`. Opt-ins come only from the `[swarog]` table below.
- `KOVAL_HARDWARE_JSON`, which the server provides (below), and `KOVAL_LDFLAGS`, `KOVAL_C_TARGET`, `KOVAL_CC_FLAGS`, `KOVAL_SOURCE_DIR`, `KOVAL_AS` and `KOVAL_FETCHED_DIR`, which it uses for C/C++ builds.

Other `KOVAL_*` names are free for projects to use (for example `KOVAL_AVX2=1`).

### Automated Hardware Context: `KOVAL_HARDWARE_JSON`
The compilation worker writes the hardware profile of the job to a `hardware.json` file and sets the environment variable (in the microVM the path is `/run/in/meta/hardware.json`):
```bash
KOVAL_HARDWARE_JSON=/path/to/hardware.json
```
The file is the normalised profile that the cache key covers: benchmark-noise fields (memory bandwidth and latency, disk speed) are zeroed, so do not branch on them in `build.rs`.
Your `build.rs` script can parse this file directly using `serde_json` to configure target-specific parameters at compile time without relying solely on static flags.

---

## 3. Real `koval.toml` Example

Below is a complete, production-ready `koval.toml` demonstrating vector optimization flags, memory alignment configurations, and GPU features:

```toml
# koval.toml

# Rule 1: Enable AVX2 vector optimizations if supported by the CPU
[[rules]]
cpu_flags = ["avx2", "sse4_1"]
rustflags = ["-C", "target-feature=+avx2"]
env = { MY_APP_VECTORIZED = "true" }
features = ["avx2-acceleration"]

# Rule 2: Configure high performance caching rules if target RAM bandwidth is high
[[rules]]
min_cores = 8
min_memory_gb = 15.5
min_memory_bandwidth = 20000.0
env = { MY_APP_CACHE_SIZE = "4194304" } # 4MB cache size

# Rule 3: Enable Direct IO drivers if file system and io_uring support it
[[rules]]
require_io_uring = true
require_o_direct = true
min_storage_read_mbs = 400.0
features = ["direct-io-driver"]

# Rule 4: Enable GPU acceleration if matching graphics card VRAM exceeds 8 GB
[[rules]]
min_gpu_vram_gb = 8.0
rustflags = ["-C", "opt-level=3"]
features = ["gpu-accelerated"]
```

---

## 4. The `build.rs` and Cargo Integration

When Koval builds your project, it aggregates all matching features, passes them as `--features` to your compiler, and injects matched `env` keys as compile-time environment variables. 

### build.rs Integration Pattern
Your `build.rs` script can dynamically inspect these injected environment parameters and write configuration definitions for your Rust source files. You must implement safe fallbacks for standard developer environments.

```rust
// build.rs
use std::env;
use std::fs::File;
use std::io::Write;
use std::path::Path;

fn main() {
    // 1. Read environment parameters injected by koval.toml matched rules
    let vectorized = env::var("MY_APP_VECTORIZED")
        .unwrap_or_else(|_| "false".to_string());
    let cache_size = env::var("MY_APP_CACHE_SIZE")
        .unwrap_or_else(|_| "1048576".to_string()); // Default: 1MB

    // 2. Generate configuration header file
    let out_dir = env::var("OUT_DIR").unwrap();
    let dest_path = Path::new(&out_dir).join("koval_config.rs");
    let mut f = File::create(&dest_path).unwrap();

    writeln!(
        f,
        "pub const APP_VECTORIZED: bool = {};\n\
         pub const APP_CACHE_SIZE: usize = {};",
        vectorized, cache_size
    ).unwrap();

    // Re-run build script if koval.toml changes
    println!("cargo:rerun-if-changed=koval.toml");
}
```

### Cargo.toml Feature Declarations
All features listed in the `features` arrays inside your `koval.toml` rules must be explicitly declared in your project's `Cargo.toml`:

```toml
# Cargo.toml

[package]
name = "my_computation_engine"
version = "0.1.0"
edition = "2021"

[features]
default = []
avx2-acceleration = []
direct-io-driver = []
gpu-accelerated = []
```

When a request names a `package`, cargo gets `-p` with it, and the features
must be declared by that package. One exception: in a workspace that has a
root package and uses cargo's old resolver (a root edition before 2021 and no
`resolver = "2"` or newer), cargo gives `--features` to the root package, and
the named member is built without them, with no error.

---

## 5. Local Verification

To verify that your rules and configuration map correctly, run these two local compiler checks:

```bash
# 1. Standard build verification (simulating standard development compilation)
cargo check --all-targets

# 2. Optimized simulation (manually providing environment variables and matching features)
MY_APP_VECTORIZED=true \
MY_APP_CACHE_SIZE=4194304 \
cargo check --features "avx2-acceleration direct-io-driver"
```

---

## Recipes: a `koval.toml` from the person who builds

Most projects have no `koval.toml`. A **recipe** is one that you bring: the same
format, in a file on your computer.

```bash
koval plan https://example.org/project --recipe my-recipe.toml    # shows what would come from it
koval build https://example.org/project --recipe my-recipe.toml --wait
```

`koval` reads the file and sends its text (the field `recipe` of `POST /build`
and `POST /plan`, at most 64 KiB). The server is never given a path. A recipe can
name addresses for the server to fetch from, only in [`[[fetch]]`](#sources-the-build-would-download-fetch) and only with a
digest or a full commit. Nothing is written into the project: a program of the
build does not see the recipe.

### Who wins

| | Source | |
|---|---|---|
| 1 | options of the request (`--make-arg`, `--source-dir`, ...) | [how each is combined with the file](#what-a-build-request-can-set-and-who-wins) |
| 2 | the recipe | every table it has, whole |
| 3 | the project's `koval.toml` | the tables the recipe does not have |
| 4 | defaults | |

**A table in the recipe stands for the project's whole table of that name.** With
`[c]` in the recipe, nothing of the project's `[c]` is used, also not the keys
your recipe leaves out; with one `[[rules]]`, none of the project's rules; an
empty `[c]` clears the project's. Tables you do not write stay as the project has
them. The one exception is `[swarog]`: it is laid over the project's, because it
may only make the check stricter.

`koval plan` lists every table with the files it comes from, and every flag and
argument with its own source (`recipe [c] make_args`). For `[swarog]` it names the
source of each key. It warns about every table of the project that the recipe
replaces: look there for a test (`[time_travel]`) or link rules (`[swarog_ext]`)
that the project asks for and your recipe drops or softens.

### What a recipe may do

You may have the recipe from a stranger. It can do what a build request or a
`koval.toml` can do, and that happens in the build VM. Read `[[rules]]` and `[c]`
before you use it: they decide what program you get.

| Table | From outside | Why |
|---|---|---|
| `[[rules]]` | yes | Flags, features and environment of the build. The [blocked variables](#environment-variable-security--blocklist) stay blocked. |
| `[defaults]` | yes | Turns off flags for your CPU, never the check of the result. |
| `[c]` | yes | The same as the request's `cmake_args`, `configure_args`, `make_args`, `meson_args` and `source_dir`, with the same limits; `source_dir` is a directory of the project. |
| `[image]` | yes | Names of blocks that the administrator of the server installed, never a file or an address. |
| `[source]` | yes | The request can ask for submodules too. The project says which; `submodule_depth` stays within the server's limit. |
| `[[fetch]]` | yes | Sources that the server fetches for the build, each with a digest or a full commit, under the same rules of addresses as the project. The recipe decides what code goes into the program: compare the addresses and digests with those of the makers. |
| `[cache]` | yes | Constants with the cache sizes of your profile. |
| `[swarog]` | only stricter | `enable = true` or `"auto"`, `allow`, `on_violation = "error"`. Refused: `enable = false`, `enable = "scan"`, `on_violation = "warn"` and `[[swarog.exception]]`, which would let instructions through that your CPU does not have. Only the project's own file can do that. |
| `[swarog_ext]` | yes | Names of rules that are part of the server. No table names a file today; if one ever does, it means a file of the project, never one beside the recipe. |
| `[time_travel]` | yes | A test in the build VM; `run` is a program the build returns. It can take the place of the project's test; the plan warns. |
| `[guard]` | only stricter | `policy = "warn"` or `"deny"`. Refused: `"off"`. The strictest of the server, the request, the recipe and the project holds; a recipe accepts no advisory. |
| any other | no | Refused with its name, so that a new table is not open to recipes before somebody has decided it. |

A recipe is checked before the job is stored: an invalid one is refused with
**400**, and the message starts with `recipe` and names the table. What only the
project can show (its build system, a missing directory) fails the job as it does
for `koval.toml`. Unknown keys are treated as in `koval.toml` (section 2). A
project whose own `koval.toml` cannot be parsed is not repaired by a recipe.

### A recipe from KOVAL's suggestions

When a C or C++ build fails, or leaves something out, KOVAL may suggest options
([api.md](api.md)). `koval` can write them as a recipe:

```bash
koval job status JOB --write-recipe my-recipe.toml
koval build https://example.org/project --recipe my-recipe.toml --wait
```

The second line is printed for you, with the options that no table can say
(`--ref`, `--target`, `--binary`, `--bin`). The file holds a whole `[c]`: what the
project's `[c]` says now and the suggested options, because a recipe takes that
table's place. If the job already had a recipe, name it with `--recipe OLD`: its
other tables are kept (its comments are not). The file must be new; `koval` never
replaces one. A suggestion is not proven until a build with it passes.

`koval` writes only the keys that a suggestion can have, and nothing at all when
the server's answer holds others, characters that cannot be seen, or more than
64 KiB. A SWARog opt-in (`[swarog] allow`) that the job asked for and your earlier
recipe does not have is not put into the file: it can change what the program
does, so it stands in the printed command as `--swarog-allow`.

### What is recorded

- **Cache**: what the recipe changes is part of the key, not its text. A recipe
  that differs only in a comment, or options that say the same, find the same
  result.
- **Signed statement, answer to the build, job status, panel**: the SHA-384 of the
  recipe, as `sha384sum my-recipe.toml` prints it. The text itself is in none of
  them: keep the file. KOVAL's suggestions for such a job do repeat the `[c]` that
  a next recipe needs. The statement also names the arguments and the directory
  that the build had.
- The optimized build of [PGO](api.md) takes over the recipe of its instrumented
  build, and a queued job keeps it over a restart of the server.

---

## C and C++ projects

For a project with a `CMakeLists.txt`, `meson.build`, `configure` or `Makefile`
(the first of these that is there decides; and no `Cargo.toml`), the same `[[rules]]` conditions apply, and these output
fields are used instead of `rustflags`:

| Field Name | Type | Description |
|---|---|---|
| `cflags` | Array of Strings | Added to `CFLAGS` and `CXXFLAGS`. |
| `cxxflags` | Array of Strings | Added to `CXXFLAGS` after `cflags`. |
| `ldflags` | Array of Strings | Added to `LDFLAGS`. A plain Makefile gets them on make's command line, after its own `LDFLAGS` (see below). |
| `env` | Table | Environment for the build (for example `CC = "clang"`). |

Each flag must be one token without whitespace. `-ffp-contract=off` is added
automatically when `-mfma`, `-march=` or `-mcpu=` is present, unless you set
`-ffp-contract=` yourself; Koval never adds `-ffast-math`. Build tools read
`CFLAGS` from the environment, so a plain `Makefile` must use `CFLAGS ?=` or
`CFLAGS +=` for them to take effect. Koval's `CFLAGS` replace a
`CFLAGS ?= -O3` in a Makefile and the `-g -O2` default of `configure`, so
`-O2` is added when `cflags` have no `-O` level; put another level into
`cflags` to change it. CMake builds are `Release` builds: their level wins. Meson builds are
`--buildtype=release`, and no `-O2` is added for them. There is no network in the build:
keep dependencies in the repository, or name them in [`[[fetch]]`](#sources-the-build-would-download-fetch). See `docs/plugins.md` for the whole flow.

**Link flags in a plain Makefile.** When Koval has link flags (`ldflags` of a
rule, `[swarog_ext]` link rules, PGO), it reads the value your Makefile gives
`LDFLAGS` (with none in the environment, so `?=` applies your default) and
runs `make LDFLAGS="<yours> <Koval's>"`. `=`, `:=`, `+=` and `?=` are kept, and
`override LDFLAGS += ...` keeps working. Limits: target-specific values
(`prog: LDFLAGS += -lm`) are replaced; sub-makes get the top Makefile's value
instead of their own; a recipe that does not use `$(LDFLAGS)` does not get the
flags (for link rules the job then fails with `KV-B0010`); a value that
depends on the goal or on automatic variables is read without them. Without
Koval link flags, make runs as before.

```toml
[[rules]]
cpu_flags = ["avx", "sse4_2"]
cflags = ["-O3", "-mavx", "-msse4.2"]
ldflags = ["-Wl,-O1"]
```

**Libraries** a project installs are returned with its headers and pkg-config
files (layout: `api.md`, section 3). CMake builds are configured with
`CMAKE_INSTALL_LIBDIR=lib`.

### 32-bit x86 (`i686-unknown-linux-gnu`)

C and C++ projects (CMake, autotools, plain Makefiles) also build for 32-bit
x86, for Debian 12 and newer.

**When.** A request that names `target` wins. Without one the server chooses
`i686-unknown-linux-gnu` when the profile's CPU flags are a real x86 list
(`fpu`) without long mode (`lm`), for example a Celeron M or Pentium M. A
64-bit CPU with a 32-bit userland cannot be seen in the flags: the installer
looks at the userland itself (`getconf LONG_BIT`) and names the target. `POST
/plan` shows the chosen target.

**Libraries.** The programs are compiled and linked against a Debian 12
(bookworm) i386 sysroot in the build image, so they need no newer glibc
(2.36), libstdc++ (`GLIBCXX_3.4.30`) or libgcc than Debian 12 has; the server
refuses a result that does. The newest glibc version a result needs is in
`build_metadata.c_target.glibc_required`, and the installer refuses a system
with an older one. C++ uses the headers of GCC 12's library: newer library
features (`<format>`, `<print>`, ...) are not there, although the compiler is
gcc 14.

**Rust projects** asked for `i686-unknown-linux-gnu` (the installer does not
know the language) are built for `i686-unknown-linux-musl`: a static program.
The plan, the cache and the provenance name the musl target.

**Compiler flags.** The image's wrappers put these in front of every compiler
call, so they hold also when a Makefile assigns `CFLAGS`; the project's own
flags come later and win.

| Flag | When | Why |
|---|---|---|
| `-march=i686` | always | Debian's i386 baseline. |
| `-msse2 -mfpmath=sse` | the CPU has SSE2 | Floating-point results equal to 64-bit ones. The x87 unit keeps 80-bit intermediates and rounds differently. Without SSE2 the x87 is used and results can differ. |
| `-D_FILE_OFFSET_BITS=64` | always | Files over 2 GiB and 64-bit inode numbers. A library built this way has 64-bit `off_t` in its interface: compile programs that use it the same way. |

`_TIME_BITS=64` is **not** set: Debian left i386 out of its 64-bit `time_t`
transition, so the system libraries there use a 32-bit `time_t`, and it
overflows in 2038. A `[time_travel]` test shows that.

Features of the profile's CPU above the baseline (SSE3 and newer) are added to
`CFLAGS` as for x86-64, with `-mtune=generic`; a CPU with nothing above SSE2 gets
no `CFLAGS` from Koval, so the project's own default (`-O2`) stays. The stack is aligned to 16 bytes, gcc's and clang's
default on Linux i386; no flag is needed.

**The build itself** runs on the 64-bit build VM under `setarch i686`, so
`uname -m` says `i686`. It is not a cross build: configure tests and tools
built during the build run. `gcc`, `g++`, `cc`, `c++`, `clang`, `as`, `ld` on
`PATH` are 32-bit, so a hard-coded `CC = gcc` is fine. CMake looks for
libraries and packages in the sysroot and in the project only, and
`pkg-config` in the sysroot. Only the C and C++ libraries are in the sysroot
(no zlib or other system libraries: vendor them). `gcc
-dumpmachine` still prints `x86_64-linux-gnu` (it is the 64-bit compiler with
`-m32`): a Makefile that chooses code by it chooses the 64-bit one, and the
build fails; set its architecture variable in `make_args`.

**What fails.** x86-64 assembly (the assembler refuses it, and the log says
that this was a 32-bit build), `-m64`, a compiler named by a full path outside
the toolchain (every returned ELF file must be 32-bit), and instructions the
CPU lacks that cannot be proven guarded: the CPUID proofs exist for x86-64
code only. With `[swarog] enable = "auto"` (the default) SWARog lowers
intrinsics, also those chosen at run time, and general-purpose and SSE3 to SSE4.2
instructions in assembly files (`plugins/swarog/docs/assembly.md`); hand-written AVX assembly needs the
project's own switch to leave it out.

**`__builtin_cpu_supports`.** GCC's CPU test (and `__builtin_cpu_init`) links
libgcc's detection code, which runs `xgetbv` after testing OSXSAVE. In 32-bit
code that test cannot be proven, so such a program is refused even when SWARog
lowered all its intrinsics. A test written with `<cpuid.h>` passes. A project
that cannot change may accept the instruction itself, knowing that this is the
deprecated `[[swarog.exception]]` (features `["xsave"]`).

### CMake options: `[c] cmake_args`

The guest runs a fixed `cmake` command. To pass project options (the
`-D...` cache definitions a project documents, for example
`-DBUILD_SHARED_LIBS=OFF`), list them in the `[c]` table:

```toml
[c]
cmake_args = ["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL=OFF", "-DLLAMA_BUILD_TESTS=OFF"]
```

Upstream projects usually have no `koval.toml`; send the same list as the
`cmake_args` field of the `POST /build` request instead (see `docs/api.md`).
The two lists are joined, the file's first. Rules, enforced by the server
before any build starts:

- Each entry is one `-DNAME[:TYPE]=VALUE` with `TYPE` one of `BOOL`,
  `STRING`, `PATH`, `FILEPATH`. `NAME` is `[A-Za-z_][A-Za-z0-9_]*`; `VALUE`
  may only use `A-Z a-z 0-9 . _ + , / : = @ -` (no spaces, `;`, `$`, quotes).
- At most 64 entries, each at most 256 bytes.
- Variables starting with `CMAKE_` (any case) are refused: Koval owns the
  compilers, flags, toolchain files, project includes, install prefix and
  build type. Use `cflags`/`cxxflags`/`ldflags` for flags.
- A variable may be defined once; a request entry that redefines a variable
  of `koval.toml` is refused as a duplicate.
- Only CMake projects take them. For autotools, a plain Makefile or a Rust
  project, the job fails with an error before the VM starts.
- The arguments are part of the build cache key, in order. A PGO optimize job
  inherits the arguments of its instrumented job.

### `configure` and `make` arguments: `[c] configure_args`, `[c] make_args`

```toml
[c]
configure_args = ["--enable-avx", "auto"]           # ./configure projects
make_args = ["TARGET=SANDYBRIDGE", "DYNAMIC_ARCH=0"]  # configure and Makefile projects
```

No value passes through a shell. Both lists take at most 64 entries of at most
256 bytes, and a name may be given once. Values use only
`A-Z a-z 0-9 . _ + , / : = @ -`.

- `configure_args`: `--name`, `--name=value`, or one bare word (BLIS wants a
  configuration name such as `auto`). The directory and machine options
  (`--prefix`, `--libdir`, `--host`, ... and their abbreviations) and
  `VAR=value` are refused. Koval's `--prefix=/usr` comes first.
- `make_args`: `VAR=value` or a goal name. Variables are given to every `make`
  call, goals only to the call that builds (Koval runs `make install` itself).
  Options (`-j`, `-f`, `--eval`, ...) are refused, and so are `SHELL`,
  `MAKEFLAGS`, `DESTDIR`, `prefix`/`PREFIX`, `CC`, `CXX`, `CFLAGS`, `CXXFLAGS`,
  `LDFLAGS` and `KOVAL_*`, `SWAROG_*`: use `cflags`, `cxxflags` and `ldflags`
  of a rule for flags. Refused too is what decides where the tools of the build
  image are found: `PATH`, `LD_*`, `AS`, `PKG_CONFIG_LIBDIR` and the other names
  under [Environment Variable Security](#environment-variable-security--blocklist).

A list given for a build system that has no such step fails the job before the
VM starts.

**Example: zstd 1.5.7.** For a target without BMI2 its default build fails with
`KV-B0002`: zstd compiles BMI2 copies of some functions and BMI2 assembly and
chooses at run time, and the scan cannot prove every such path. Built without
them it passes:

```json
"make_args": ["MOREFLAGS=-DDYNAMIC_BMI2=0"]
```

`DYNAMIC_BMI2=0` also leaves out the assembly unless the compiler itself targets
BMI2; a target with BMI2 still gets it, through `-mbmi2`.

### Meson options: `[c] meson_args`

```toml
[c]
meson_args = ["-Denable_tests=false", "-Ddefault_library=static"]
```

A project with a `meson.build`, and no `CMakeLists.txt` beside it, is built with
Meson. Meson is not in the build image: the server needs the
[block](#tools-that-the-build-image-does-not-have-image-blocks) `meson`, which the
project then gets by itself; without it the job fails before the VM starts and
says so. Tried with Meson 1.7.0: a small project for 64-bit and 32-bit x86, and dav1d
1.5.5 for 64-bit.

- Koval runs `meson setup --prefix=/usr --libdir=lib --buildtype=release
  --wrap-mode=nodownload`, then `meson compile` and `meson install`. Flags of the
  rules reach it as `CFLAGS`, `CXXFLAGS` and `LDFLAGS`, the compilers as `CC` and
  `CXX`.
- Each entry is `-Dname=value`, or `-Dsubproject:name=value`. At most 64 entries
  of at most 256 bytes; a value has only `A-Z a-z 0-9 . _ + , / : = @ -`; a name is
  given once.
- Refused, also for a subproject: the directories (`prefix`, `libdir`, ...),
  `buildtype`, `optimization`, `debug`, `backend`, `wrap_mode`, `b_pgo`, the
  search paths, and every `*_args`: flags come from `cflags`, `cxxflags` and
  `ldflags` of a rule.
- **Subprojects are not downloaded** (wrap files): they have to be in the
  repository or come as git submodules. `[[fetch]]` does not put sources into
  `subprojects/`.
- **Assembly for nasm** (`.asm`) is not changed by SWARog, and no CPUID test is
  seen around it when it is called through a table of functions. A project that
  brings AVX2 or AVX-512 code this way fails with `KV-B0002` for a CPU without
  them: use its own switch, such as `-Denable_asm=false` of dav1d. KOVAL suggests
  a switch for the assembly when it finds the refused functions in the `.asm` files
  and the project's options file has one. It also suggests `boolean` and `feature`
  options that are named after a CPU feature the target lacks, as it does for CMake.

### Tools that the build image does not have: `[image] blocks`

```toml
[image]
blocks = ["meson"]
```

A **block** is a file of the server with more tools, which its administrator has
installed ([install.md](install.md#blocks-more-tools-for-the-build-images)). A build
that asks for it gets the tools in `/usr`, beside those of the image; no image is
built for that. A request names blocks with `blocks` (`koval build --block meson`).

| Block | Tools | Comes by itself |
|---|---|---|
| `meson` | Meson, ninja, nasm | for a project that is built with Meson |

- The lists of the file and of the request are joined; at most 8 blocks.
- A block says which tools are there, not how the project is built: a CMake
  project with the block `meson` stays one. CMake then uses ninja, and finds nasm.
- A name that the server does not have fails the job before the VM starts, and the
  message names those that it has. So does a block that was made for a build image
  with other versions of the packages that it needs.
- No file of a block takes the place of one of the image or of another block: then
  the job fails before anything of the project runs.
- A build cannot change the block: its disk is read-only, and each build has a copy of
  its own. (Like all of its machine, it can hide the tools from itself.)
- The SHA-256 of each block is part of the cache key and stands in the signed
  statement (`image:block:meson`); `koval plan` names the block, its digest and who
  asked for it.
- Every language may ask for blocks, in the Firecracker sandbox only.
- A library is another matter: the build image has few development packages, and no
  option adds one today. When a build stops because CMake, pkg-config, Meson or
  `configure` did not find a package, the job's message says so and names it. What
  is left is a switch of the project that does without it, or the library's source
  in the project, as a submodule or through [`[[fetch]]`](#sources-the-build-would-download-fetch).

### A project in a directory: `[c] source_dir`

The build system is looked for in the root of the repository. When a C/C++
project is in a directory of it, name the directory:

```toml
[c]
source_dir = "source"
```

- A relative path of at most 256 bytes, with `A-Z a-z 0-9 . _ + , / = @ -`; no
  `..`, no `.git`. Every part of it must be a real directory of the
  repository, not a symbolic link; otherwise the job fails before the VM starts.
- `koval.toml` itself, submodules and everything else stay relative to the root,
  and the build sees the whole repository.
- Only C/C++ projects take it. A Rust project in a directory is not built so.
- It is part of the build cache key, and the signed statement names it,
  whether it comes from the request, a recipe or `koval.toml`.

`git` works in the build (a project may ask it for its commit), but the checkout
has one commit and no tags, so `git describe --tags` finds nothing.

### What a build request can set, and who wins

A project without a `koval.toml` (most upstream projects) gets the same
settings from the request body of `POST /build` (`api.md`), or all of them from a
[recipe](#recipes-a-kovaltoml-from-the-person-who-builds). "The file" is the recipe
when it has that table, else `koval.toml`:

| Request field | The file | When both are given |
|---|---|---|
| `cmake_args` | `[c] cmake_args` | joined, the file's first; a variable given twice is refused |
| `configure_args` | `[c] configure_args` | joined, the file's first; a name given twice is refused |
| `make_args` | `[c] make_args` | joined, the file's first; a name given twice is refused |
| `meson_args` | `[c] meson_args` | joined, the file's first; a name given twice is refused |
| `blocks` | `[image] blocks` | joined |
| `source_dir` | `[c] source_dir` | the request wins |
| `submodules` | `[source] submodules` | the request wins (`true` or `false`); the depth stays the file's |
| `swarog.enable` | `[swarog] enable` | the request wins, but it can only ask for more checking: `true` or `"auto"` (`"auto"` does not weaken the file's `true`) |
| `swarog.allow` | `[swarog] allow` | the request's list replaces the file's |
| `guard.policy` | `[guard] policy` | the strictest of the server, the request, the recipe and the file |
| `guard.allow` | none | a project cannot accept an advisory for itself |
| `binary`, `binaries`, `package`, `target` | none | |

**Static libraries.** No CPUID guard can be proven in an `.a` (it is not
linked). When only static libraries have instructions the target lacks, or
cannot be scanned (link-time-optimisation code), they are **left out of the
result** and the job succeeds: the job's warnings, log, `build_metadata`
(`swarog.left_out`) and provenance name each one, with the count and the first
reason. Programs and shared libraries linked with that code are checked on
their own. The job fails instead when the library is named (a `make` goal with
its file name, or a `[[swarog.exception]]` for it) or when nothing else would be
returned. pkg-config and CMake files of the project may still name a library
that was left out.

**Code that cannot be decoded.** A program or shared library of the result
whose control flow reaches bytes that are no instruction the server knows (a
newer instruction, or data taken for code) was **not fully checked**
([swarog-doctor.md](swarog-doctor.md#bytes-that-do-not-decode)). Under
`on_violation = "error"` the job fails (`ISA scan failed: ...`); under `"warn"`
and `"scan"` it succeeds with a warning and
`build_metadata.isa_scan.status = "incomplete"`. A rebuild with SWARog, a proven
CPUID guard or an exception does not change this. Tables in the code that nothing
runs into (OpenSSL's AES tables, for example) are only counted. Object files and
static libraries are not linked, so these bytes are only counted there, and
whether they are code is not known; a returned program that links them is
checked on its own.

**Files nobody read.** The scan reads x86 programs and libraries. Every other
file of the result is listed in `build_metadata.swarog.unread`
([api.md](api.md)). Scripts, other executable files, programs for other machines
or systems, archives and x86 files the scan could not read also get a warning and
`isa_scan.status = "incomplete"`; headers, texts, pkg-config and CMake files are
only listed. The job does not fail for this.

One instruction outside the profile is accepted: `prefetchw` in 64-bit code. It
is only a hint (sources: `swarog-doctor.md`). The job's warnings name the file
and the count. It is accepted only for a target with SSSE3 (Core 2 or newer) or
AMD's `3dnow`/`3dnowprefetch`; for a plain x86-64 target and in 32-bit code it is
a violation like any other.

Only the project's own `koval.toml` (no request and no recipe) can turn the ISA check off, set `on_violation = "warn"` or add
exceptions. `swarog.allow` of a request is not about checking: it selects
weaker lowerings, and some of them change results (`fma-unfused` rounds twice). Everything the request sets is part of the cache key and of the
signed provenance, and `koval plan` shows it with its source.

### Cache parameters of the target: `[cache] defines`

Opt-in (default off). The probe's structured caches (`docs/hardware-profile.md` 6.1.1) are passed to the build:

```toml
[cache]
defines = true
```

Names follow the cache-parameters convention CPC-1 (`CACHEPARAMS_*`), bytes and counts only:

| Name | Value |
|---|---|
| `CACHEPARAMS_VERSION` | `1`. |
| `CACHEPARAMS_L1D_BYTES`, `_L2_BYTES`, `_L3_BYTES` | Size in bytes of one instance of that cache. |
| `CACHEPARAMS_L1D_WAYS`, `_L2_WAYS`, `_L3_WAYS` | Associativity. |
| `CACHEPARAMS_L1D_SHARERS`, `_L2_SHARERS`, `_L3_SHARERS` | Logical CPUs sharing one instance (per-thread share = bytes / sharers). |
| `CACHEPARAMS_LINE_BYTES` | L1d line size (else the profile's `cache_line_size`). |
| `CACHEPARAMS_PAD_BYTES` | Distance against false sharing: the line size, at least 128 on x86 and AArch64. |

A value the profile does not know (or that is 0) is left out, never passed as 0. The profile describes the caches of one logical CPU, the one the probe measures on ([hardware-profile.md](hardware-profile.md#6-fields)), so on hybrid CPUs the values are those of a fast core, not the minimum over core classes (planned).

- **C/C++:** `-DCACHEPARAMS_L1D_BYTES=32768 ...` in `CFLAGS` and `CXXFLAGS` (a plain Makefile that sets `CFLAGS` itself, or `make CFLAGS=...` on the command line, overrides them; delivery through a compiler wrapper is planned). **Rust:** the same names as environment variables for `build.rs` (read them with `option_env!`; `cargo:rerun-if-env-changed` is not needed, a different value is a different cache key).
- **GCC only:** when both `CC` and `CXX` are GCC (the default for non-PGO jobs), the build also gets `--param=l1-cache-size=<KiB>`, `--param=l1-cache-line-size=<bytes>` and `--param=l2-cache-size=<KiB>` (GCC wants KiB for sizes). This deliberately overrides GCC's own values; for example `-march=native` on some machines sets `l2-cache-size` to the L3 size, here the real L2 is passed. Clang has no such params, so they are never passed to clang (PGO jobs use clang by default, and so does any project that sets `CC = "clang"`). Future work: Polly's `-polly-target-1st-cache-level-size` / `-2nd-` (bytes) are the matching clang hook; Polly itself is not enabled.
- Only values the profile knows are passed; an old profile without `caches` gives at most the line size values. Use `#ifdef` / `option_env!` for them (an absent value means: use your default).
- The values are part of the build cache key exactly when the option is on (they are part of the flags or the environment). With the option off nothing changes and the structured caches are not in the key.
- Unknown keys in `[cache]` and non-boolean values fail the job.

### SIMD intrinsics above the target: `[swarog]`

C/C++ and Rust projects for x86 are checked against the target CPU: the server
disassembles the returned binaries (on the host, not in the VM) and compares
every instruction with the profile's CPU features. When a build contains
instructions the target cannot execute (for example an AVX2 kernel compiled
with `-mavx2`, or a Rust function with `#[target_feature(enable = "avx2")]`,
for an Ivy Bridge), Koval rebuilds it once with
[SWARog](../plugins/swarog/README.md), which lowers the intrinsics to what the target
has, and returns that build if it is clean.

Every result of a build for x86 is scanned, also for a profile that names
nothing above the baseline (or nothing at all). When nothing was checked, the
job's `build_metadata.isa_scan` has `status: "not_run"` and says why: `enable =
false`, a target other than x86, a server without the VM sandbox, or a result
with no x86 code that could be read.

```toml
[swarog]
enable = "auto"          # "auto", "scan", true (always build with SWARog) or false (no SWARog, no check)
on_violation = "error"   # default; "warn" returns an out-of-target build with a warning
allow = []               # opt-ins: "rtm-abort", "clflush-nop", "rdtscp-lfence", "rdseed-getrandom", "aes-table", "fma-unfused"
x87 = "fast"             # "fast" (default: 80-bit x87 intermediates, warn) or "exact" (round float after each op; double still warns)
```

- **Default.** A `[swarog]` table without `enable` means `"auto"`. Without any
  `[swarog]` table, C/C++ projects get `"auto"` and Rust projects get `"scan"`:
  the build is returned as it is, and instructions above the target only produce
  a warning. Many crates keep fast versions behind `is_x86_feature_detected!`,
  which are safe, but the scan cannot prove every such guard. A Rust project whose intrinsics
  are *not* behind such a check should set `enable = "auto"`.
- **The hint of a Rust warning.** With that warning the job says whether SWARog
  can help and how to switch it on: the lines for `koval.toml` and, where one
  build can be asked for it, `koval build <project> --swarog auto`. It says so
  when SWARog cannot help (no replacement for the features, only the
  precompiled standard library, no SWARog in the server's Rust image, or its plugin switched off) and when
  it cannot tell (code that is not a Rust function, no function names, more
  places than were examined). It switches nothing on. When something may
  remain, it suggests `enable = true` with `on_violation = "warn"`: `"auto"`
  would return the plain build or fail.
- `"scan"` never rebuilds and never fails a job; `allow` and `on_violation` do
  not apply to it.
- `"auto"` never changes a build whose binaries fit the target. For C/C++ the
  rebuild uses the image's clang 19 with the SWARog plugin instead of gcc, and
  adds `-ffp-contract=off`. For Rust it uses the same rustc with the plugin
  loaded for the target crates (not for build scripts and proc-macros);
  `#![feature]` stays refused and incremental compilation is off.
- When the rebuild under `"auto"` does not finish (time limit, the VM did not
  start, a server error), that says nothing about your project. With
  `on_violation = "warn"`, or when only static libraries (which are then left
  out) do not fit, the job is `done` with the plain build,
  `build_metadata.swarog.rebuild_failed` and a warning say why, and the result
  is not cached: build again. Otherwise the job fails with `KV-B0002` and the
  message says that the rebuild did not happen. A rebuild in which your
  project fails to compile is not such a case: a `done` result after it is
  cached like any other.
- A build that still does not fit fails with `KV-B0002` (`isa_violation`),
  naming the instructions and functions. Set `on_violation = "warn"` when the
  out-of-target code only runs after a CPUID check that the server cannot prove.
- SWARog cannot be applied when a C/C++ project sets `CC`/`CXX` itself, for PGO
  jobs under `"auto"` (use `enable = true`), or when the image has no plugin;
  `enable = true` then fails with `KV-B0003` (`swarog_failed`), as it does when
  the pass refuses an intrinsic (no lowering, `RDSEED` or another opt-in not given).
- A Rust project cannot replace the compiler in a SWARog build: `build.rustc`,
  `build.rustc-wrapper` and `build.rustc-workspace-wrapper` in
  `.cargo/config.toml` have no effect. `-Z` options in
  `rustflags` fail as on any stable compiler, and `-C no-prepopulate-passes`
  (which would disable the plugin) is refused with `KV-B0003`.
- Lowerings are exact. On 32-bit targets without SSE (`float`) or SSE2 (`double`),
  LLVM uses the 80-bit x87 unit by default (`x87 = "fast"`), which warns once per
  module and records `guest_report.x87`. Setting `x87 = "exact"` rounds every
  `float` `+ - * / sqrt` result through a 32-bit volatile store/load (no warning
  for float-only code; `double` is not exact yet and still warns; x87 NaN
  differences are documented in `plugins/swarog/docs/guarantees.md`).
  The other documented exceptions (FMA on `double`, and on
  `float` without SSE2, ignores MXCSR rounding modes and DAZ; exception flags;
  `dpps` NaN payloads) and the opt-ins, which
  approximate on purpose, are listed in `plugins/swarog/README.md`.
- What was lowered, the scan and the plugin version are in the job's
  `build_metadata` (`docs/api.md`) and, when SWARog was applied, in
  `koval-swarog.json` inside the artifact. A build that returns a file of that
  name itself fails, with or without SWARog.

Design and details: `plugins/swarog/docs/koval-integration.md`.

#### CPUID-guarded code

Code that runs only after a CPUID check never runs on a CPU that lacks the
feature. The server proves this from the machine code (`swarog doctor` guard
detection, [swarog-doctor.md](swarog-doctor.md)) and accepts the proven
instructions without any configuration; they are recorded in
`build_metadata.swarog.guarded`. The proof must cover the feature the
instruction needs (a test of SSE4.2 does not cover AVX2). What cannot be
proven fails the build as `unguarded` or `unknown`, with the reason:
dispatch tables, flags kept in heap objects or exported variables, 32-bit
code, and code without any CPUID test. `ifunc` and `target_clones` are
accepted when the resolver tests the features on the path that returns the
code. An output the scan cannot read in full (no section headers, a truncated
file) fails the scan and says why.

#### Exceptions for what cannot be proven: `[[swarog.exception]]` (deprecated)

**Deprecated (2026-12-22):** proven guards need no exception. The key is still
honoured for code that cannot be proven, every build that uses it gets a
deprecation warning, and an entry that accepts nothing is reported so that you
can remove it. A project can name such code explicitly:

```toml
[swarog]
enable = true            # on_violation stays "error"

[[swarog.exception]]
file     = "libmtmd.so*"   # file name or glob (* and ?) of an output file; no '/'
features = ["avx2"]        # the ISA features allowed there, as the scan names them
reason   = "chosen from a table filled after a CPUID check"
until    = "guard proofs for function tables - roadmap Binary insight item 1"
```

- `file`, `features`, `reason` and `until` are all required; the server
  refuses the build with `KV-B0004` (`isa_exception_invalid`) when one is
  missing or empty.
- `until` is a date (`YYYY-MM-DD`, at most 366 days ahead) or text naming a
  roadmap item (it must contain "roadmap"). A date is valid through that day;
  from the next day every build that carries the entry fails with `KV-B0004`
  and says it expired. A roadmap item has no date: remove the entry when the
  item is done.
- A finding is covered only when its file matches and every feature it needs
  is in `features`; anything else (another file, another feature) is still an
  error under the default `on_violation = "error"`. The exception does not
  change `on_violation`.
- Covered findings do not fail the build. They are recorded as warnings
  and in `build_metadata.swarog.exceptions` (file, pattern, features,
  instruction count, `reason`, `until`).
- An exception applies to the scan, not to SWARog itself: it does not make the
  pass accept an intrinsic it has no lowering for. Under `enable = "auto"` a
  build whose findings are all covered is returned as it is, without a rebuild.
- Exceptions are part of the cache key. They need SWARog not switched off
  (`enable = false` with an exception is an error).

**Rust.** Code behind `is_x86_feature_detected!` is accepted when the proof
succeeds. Not everything is: `f64::mul_add` on a target without FMA still needs
an exception for `fma4` (`compiler_builtins` picks that version through a
function pointer). An intrinsic SWARog cannot lower still fails the SWARog
build, guarded or not; with `enable = "auto"` a build whose findings are all
proven or excepted is returned as it is, without a rebuild. See
`plugins/swarog/docs/koval-integration.md`, sections 8.5 and 8.6.

### Git submodules: `[source]`

By default only the project's own commit is fetched, and submodule
directories stay empty. A project that vendors dependencies as submodules
(for example `3rdparty/llama.cpp` in bitnet.cpp) opts in:

```toml
[source]
submodules = true        # default false
submodule_depth = 2      # default 1: only the project's own submodules
```

- The server fetches each submodule on the host in the fetch phase (the build
  VM has no network), at **exactly the commit the parent pins**: no branch is
  followed, `--depth 1` where the server allows fetching a commit, otherwise
  one fetch of the branches. Submodules of submodules are fetched down to
  `submodule_depth` levels.
- `submodule_depth` is capped by the server admin with
  `KOVAL_MAX_SUBMODULE_DEPTH` (default 3, never above 8). Asking for more is
  `KV-B0006` (`submodule_depth`), and so is a tree nested deeper than
  `submodule_depth`.
- Every submodule URL must pass the same [rules as project URLs](api.md#source-addresses)
  (https, no credentials, a public address, no redirects); `file://`, `ext::`, ssh, `git://`, local and relative
  paths, URLs starting with `-` are refused. Submodule paths must be relative
  with no `..`, empty, or `.git` components, and no parent may be a symbolic
  link. `update = ...` of anything but `checkout` (in particular `!command`)
  is refused, as is a submodule without a `.gitmodules` entry. All of these
  fail the job with `KV-B0005` (`submodule_refused`) before any build starts.
- The project, its submodules and its crates share one limit of size and time
  (`KV-B0011`, `source_limit`; the server's settings are in
  [development.md](development.md)).
- When a C or C++ build fails and directories of the project's own submodules were
  empty, KOVAL suggests `--submodules=true`. Not when the option or the table was
  given already, and not when a submodule would be refused.
- Each submodule's path, URL and commit is recorded in
  `build_metadata.source.submodules` and in the cache key.

### Sources the build would download: `[[fetch]]`

Many CMake projects download libraries while they are configured
(`FetchContent`). The build VM has no network, so such a build fails. Name the
sources, and the server fetches them before the build, checks them and hands
them over. No file of the project changes.

```toml
[[fetch]]
name = "somelib"        # as in FetchContent_Declare(somelib ...)
url = "https://example.org/somelib-1.2.tar.gz"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

[[fetch]]
name = "testlib"
git = "https://example.org/testlib.git"
commit = "0123456789abcdef0123456789abcdef01234567"
```

| Key | |
|---|---|
| `name` | 1 to 64 of `A-Z a-z 0-9 _ . + -`. Two names that differ only in capital letters are one name. |
| `url` with `sha256`, `sha384` or `sha512` | A tar archive, also `gz`, `xz`, `bz2` or `zst`. A single directory at its top is left out, as CMake does. |
| `git` with `commit` | The full commit id. A branch, a tag or the beginning of an id is refused: they can change. Submodules of the source are not fetched, and the job says so. |
| `subdir` | Optional: hand over only this directory of the source. |

- **Addresses** follow the [rules of project addresses](api.md#source-addresses): `https`, a
  public address, no user name, no query, no redirect. When an address redirects, the error names the final one if it can
  stand in the table. Release files of GitHub redirect to a temporary address
  with a query, so they cannot be named: take the archive of the tag or `git`.
- **Archives** may hold files, directories and symbolic links that stay inside the
  source, without the single directory at the top. Hard links, devices, paths out of
  the archive and `zip` are refused, and so is what programs unpack differently:
  sparse files, two names for one entry, data behind the end. A `git` source is taken
  as the commit has it, links included.
- At most 32 entries. They share the limits of size, files and time with the
  project and its submodules (`KV-B0011`).
- Only for C and C++ in the build VM. Anything wrong is `KV-B0012` (`fetch_refused`);
  in a recipe the request is refused at once.
- Name, address and digest are in the cache key, in `koval plan` (which fetches
  none of it), in `build_metadata.source.fetch` and in the signed statement.
  Nothing is downloaded when the cache has the result.

**CMake** finds each source through `FETCHCONTENT_SOURCE_DIR_<NAME>`, and
`FETCHCONTENT_FULLY_DISCONNECTED` is on: a source the table forgets is an error
that names it. A project that also unpacks archives of its own repository with
`FetchContent` needs `-DFETCHCONTENT_FULLY_DISCONNECTED=OFF` in `cmake_args`.
CMake leaves out the `PATCH_COMMAND` of a source that is handed over.

**Other build systems** find the sources in `/run/in/fetched/<name>`; the
variable `KOVAL_FETCHED_DIR` holds `/run/in/fetched`. A project option can point
there: `make_args = ["LIB_DIR=/run/in/fetched/lib"]`.

**Not covered.** `ExternalProject_Add`, and `FetchContent_Populate` with an address in
the call itself, have no setting for a source from outside: they work only when the project has an option for a source on the disk. The same
holds for a single file (`DOWNLOAD_NO_EXTRACT`), `file(DOWNLOAD)` and for `curl` or `git clone` in a script.

#### When a build fails because it wanted to download

After a failed CMake build KOVAL looks at what the project declares, with the
values CMake works out for its variables, and prints the entries:

```bash
koval job status JOB                                       # what is missing, and why
koval job status JOB --write-recipe my-recipe.toml --pin   # writes the table
```

A build stops at the first source it lacks, so a later build may name further
ones; then add `--recipe` with the recipe you have.

Address, digest and commit are the project's own words. KOVAL checks their form,
shows them and fetches nothing by itself. Often a project names only a tag, or no
digest. Then `--pin` works it out **on your computer**: `koval` downloads the
archive once, computes its SHA-256 and writes the final address, or asks the
repository which commit the tag names today. The archive is only read;
`--pin-dir DIR` keeps it in a folder. What you get this way is what the server at
the address sends today: compare it with a digest the makers publish, if there
is one. Archives of a tag are made by the hosting service, not
by the makers; should the service pack them differently one day, the digest no longer
fits and the build is refused. `git` with `commit` does not depend on that.

### Time-travel test (Y2038 and other clock overflows): `[time_travel]`

Opt-in, for Rust and C/C++. After a successful build, the build VM runs one
of the returned programs once at the real time and once per chosen instant,
with the VM's clock (`CLOCK_REALTIME`) set to that instant. A program that
passes today but fails in 2038 is reported now.

```toml
[time_travel]
run = ["mytool", "--self-test"]   # required: a returned program, then its arguments
at = ["y2038", "y2038-after", "2050-06-01T12:00:00Z"]   # default: ["y2038", "y2038-after"]
on_failure = "error"              # default; "warn" keeps the build and records a warning
timeout_secs = 60                 # default; per run, 1 to 600
```

| Preset | Instant | Why |
|---|---|---|
| `y2038` | 2038-01-19T03:14:00Z | 7 s before signed 32-bit `time_t` overflows (03:14:07) |
| `y2038-after` | 2038-01-19T03:15:00Z | after that overflow |
| `ntp-2036` | 2036-02-07T06:28:00Z | 16 s before NTP era 0 ends |
| `y2106` | 2106-02-07T06:28:00Z | 15 s before unsigned 32-bit seconds overflow |

- **The clock keeps running** from the instant. A short program started at
  `y2038` finishes before the overflow; use `y2038-after` to test the time
  after it, and `y2038` for a program that runs across it.
- **Pass means exit status 0.** The program must check something that depends
  on the time; a program that only prints its version passes everywhere.
- **Limits.** `run`: at most 32 elements of 256 bytes, no control characters;
  the first is a file name without `/`. It is an argument list, never a shell
  command. `at`: 1 to 8 different instants, each a preset or exactly
  `YYYY-MM-DDTHH:MM:SSZ`, from 2000 to 2199. Unknown keys are refused.
- **How it runs:** as root in the build VM, without network, in an empty
  working directory, with no input. `env` from `[[rules]]` is not set and
  libraries the build installed are not on the search path. The first 64 KiB
  of output of each run go to the job log.
- **Results.** `KV-B0007` (`clock_dependent_failure`): it passes at the real
  time and fails at an instant. `KV-B0008` (`time_travel_failed`): no verdict,
  because the table is invalid, the program fails at the real time too, or the
  target cannot run in the build VM. With `on_failure = "warn"` a failing program is
  recorded as a warning; an invalid table, missing results or a clock that
  could not be set still fail the job.
- **Target CPU newer than the build host.** The program runs on the build
  host's CPU. If it stops on an illegal instruction (SIGILL) already at the
  real time, the build is kept, whatever `on_failure` says, with the verdict
  `not_runnable_here` and a warning: nothing was learned about the clock.
- The tested instants and the status of each run are in
  `build_metadata.time_travel` (`docs/api.md`). They are claims from the VM
  that ran the project's code: a test for the project's benefit, not a
  security check.
- The table is part of the cache key. A cached artifact keeps the results of
  the original build. Instrumented PGO builds skip the test.
- The runs get extra time on top of the server's build limit, up to the
  sandbox's limit of 7200 seconds for the whole VM.

Only the wall clock changes: `CLOCK_MONOTONIC` does not. The test finds
failures the program reports; it does not find truncated times by itself.

### Replacing linked functions: `[swarog_ext]`

Opt-in, C/C++ only, never on by default. A SWARog Ext **link rule** replaces
a function X of the C library by a vetted implementation Y in the whole
program, or only lists where X is called. The rules ship with Koval
(`plugins/swarog/rules/link/`, format in `plugins/swarog/docs/rules.md`); a project only
chooses them.

```toml
[swarog_ext]
link = ["ct-memcmp", "audit-unbounded-copy"]   # rule ids, in any order
on_unredirected = "error"                      # default; "warn" keeps the build and records the sites
```

| Rule | Action | What it does |
|---|---|---|
| `ct-memcmp` | replace | `memcmp`, `bcmp` and `__memcmpeq` whose time does not depend on the data (no early exit), for comparisons of secrets (MACs, tokens). Same results under the C contract (the sign; zero or not). Adds `-fno-builtin-memcmp -fno-builtin-bcmp`. Slower than glibc on long buffers. |
| `audit-unbounded-copy` | detect | Lists every call of `strcpy`, `strcat`, `sprintf`, `vsprintf` and `gets` as a warning. Changes nothing. |

How a `replace` rule is applied and checked:

1. **Before the build**, in the build VM and before any code of the project
   runs, the replacement is compiled with the build's `CC`, and the rule's
   **oracle** runs: a driver calls X (the C library's) and Y on the same
   inputs (about 3,600 cases: every length up to 72, differences at the
   start, middle and end with bytes that tell signed from unsigned, long and
   random buffers, all alignments). The server makes the inputs and computes the
   correct result itself. A difference, or a driver that gives no result, fails
   the job **before the build starts** (`KV-B0009`, with the function and the
   first differing case).
2. **The build** gets `-Wl,--wrap=X` and the replacement object in `LDFLAGS`,
   and the rule's `-fno-builtin-X` in `CFLAGS` (so the compiler neither inlines
   small comparisons nor turns `memcmp` into `bcmp` or `__memcmpeq`). A build
   that ignores `LDFLAGS` or `CFLAGS` is not rewritten, and step 3 says so.
3. **After the build** the server disassembles every returned program and
   shared library and lists the calls that reach Y and the calls that still
   reach X. It also compares the Y in the program, byte for byte, with the Y in
   the oracle's driver, and fails the job (`KV-B0009`) when they differ. The
   driver comes back from the build VM, so this finds a build that linked other
   code by mistake; it does not prove anything against a project that means to
   deceive.

What step 3 cannot see is named in the record and in a warning:

- A program **without a symbol table** (`strip`): Y cannot be found by its
  name, so neither its code nor the calls that reach it are checked
  (`replacement_code` is `not_compared`). Calls of X from the C library are
  still found.
- **Static libraries and object files** are not linked, so no calls are looked
  for in them; nor in 32-bit programs (`not_examined`).
- A symbol table that **does not name Y** (`not_named`) does not show that Y is
  absent: a name can be removed.
- A program that **cannot be read in full** (no section headers, sections that
  contradict what is loaded): calls may be missing from the list. That fails
  the job (`KV-B0010`) unless `on_unredirected = "warn"`.
- Calls through a function pointer are never listed.

The **known limit** of `--wrap`: it redirects only references to an
undefined X. Calls inside an object file that defines X itself (a project
with its own `bcmp`), and calls inside shared libraries (`libstdc++` calls
`memcmp` itself; the C library's internal calls) keep using X. Koval lists
them: the first kind with each call site, which fails the job (`KV-B0010`)
unless `on_unredirected = "warn"`; the second by library, as a warning
(a claim from the build VM; such calls cannot be redirected at link time).

- Unknown rule ids, a rule listed twice, a Rust project, a target other than
  `x86_64-unknown-linux-gnu`, or builds without the Firecracker sandbox are
  refused before any build (`KV-B0009`). Unknown keys are refused.
- The record is `build_metadata.swarog_ext.link` (also in the signed
  provenance statement): per rule the hashes of its files, the flags, each
  oracle check (`pass`, the number of cases and the hash of the inputs),
  and per returned program the redirected and not redirected call sites
  (address, function, `direct`/`plt`/`got`) and what is known of the code of Y
  (`replacement_code`: `same_as_driver`, `not_named` or `not_compared`).
- `basis` in the record says whose word each part is. The oracle's output, its
  driver and the library list come from the VM that also runs the project's
  build, so they are claims, like the time-travel results. Only the call sites
  are the server's own analysis. A signature on the statement does not turn a
  claim into a check.
- The rules, their files and the policy are part of the cache key. The VM
  gets 300 seconds more for compiling and running the oracles.
- A rule without an oracle can only detect: the rule format does not allow
  a replacement without one.

### Known vulnerabilities: `[guard]`

```toml
[guard]
policy = "deny"   # off, warn or deny
```

Refuses a build of this project when a part of it has a known vulnerability. The file can only be stricter than the server and the
request, and it cannot accept an advisory. `policy` is the only key; another one fails the job. See [guard.md](guard.md).

### Reproducible timestamps: `SOURCE_DATE_EPOCH`

Every build (C/C++ and Rust) runs with `SOURCE_DATE_EPOCH` set to the
committer time of the built commit, never to the current time, so the value is
the same for every build of a commit. Build tools that honour it (compilers
for `__DATE__`, `tar`, many CMake projects) then produce stable timestamps.

Example: ggml's CMake turns `GGML_NATIVE` (which adds `-march=native`) off when
`SOURCE_DATE_EPOCH` is defined. For such projects Koval's `-m` flags (from the
default hardware rules or your `cflags`) decide the instruction set, not the
build machine.
