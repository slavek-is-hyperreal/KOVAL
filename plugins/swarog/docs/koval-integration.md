# SWARog in Koval's C/C++ and Rust builds

Dated 2026-12-18. Roadmap step 2 of "SWARog integration" (`docs/roadmap.md`): the
C/C++ guest image runs SWARog through `clang -fpass-plugin`, the host checks the
returned binaries against the target profile, and the job's metadata records what
was lowered. Code: `core/server/src/swarog.rs`, `core/server/src/worker.rs` (`run_c_in_vm`),
`plugins/c/guest-build-c.sh`, `plugins/c/build-c-image.sh`,
`plugins/swarog/lib/SWARogLower.cpp` (report).

Sections 1 to 7 describe the C/C++ integration. Rust builds (2026-12-19, roadmap step 4)
share its policy, host scan, error codes and metadata; section 8 describes what differs.

## 1. The plugin in the guest image

- The C/C++ image is Debian 13 (trixie) with clang 19 from Debian. A pass plugin
  only loads into the LLVM it was built against, so the plugin is built **inside
  the image build**, against Debian's `llvm-19-dev` (shared `libLLVM-19.so`), with
  the image's own g++ and cmake. It is not a separate artifact copied in.
- `plugins/swarog/build.sh` takes these files out of the finished images and makes the
  signed plugin package `swarog` of them (`docs/plugins.md`). A build with SWARog then
  has them on a read-only disk, under the same paths; everything below holds for both.
- `plugins/c/build-c-image.sh` builds the image with `mmdebstrap --mode=unshare`
  only (no chrootless, fakechroot or sudo). It takes the committed `plugins/swarog/` tree at
  `HEAD` (`git archive`; a dirty `plugins/swarog/` is refused), so the recorded commit is
  exactly what was built.
- **Pinned versions.** The build fails unless `clang-19`, `llvm-19-dev` and
  `libllvm19` are exactly `LLVM_PKG_VERSION` (default `1:19.1.7-3+b1`). `SNAPSHOT=`
  takes both mirrors from snapshot.debian.org, so the package set can be
  reproduced; without it the live archive is used and the `.packages` file
  records what went in.
- **Archive keys.** Only the two RSA-4096 trixie automatic signing keys are used
  (archive `04B5 4C3C DCA7 9751 B16B C6B5 2256 29DF 75B1 88BD`, security
  `5E04 A1E3 223A 19A2 0706 E20F 9904 613D 4CCE 68C6`). Their fingerprints and
  algorithms are checked against the given keyring. The Ed25519 "Stable Release
  Key 13" is left out because 256-bit curves are treated as broken
  (`docs/roadmap.md`). trixie's `InRelease` carries signatures from both kinds of
  key.
- Inside the image build the plugin is compiled, and a smoke test runs at -O0 and
  -O2: the `cmake-avx2` fixture kernel through the wrapper for `ivybridge`, then
  `check-isa.sh`, which must report 0 instructions outside Ivy Bridge, and the
  report must list `llvm.x86.avx2.permd`. Then SWARog's `ctest` runs without Intel
  SDE and without the mutation test (`SWAROG_CTEST=0` skips it). Any failure stops
  the image build.
- In the image:
  - `/usr/lib/koval/swarog/SWARogLower-llvm19.so` is the plugin.
  - `/usr/lib/koval/swarog/bin/cc` and `c++` are wrappers that exec `clang-19` or
    `clang++-19` with `-fpass-plugin=...` and `-Wno-unused-command-line-argument`
    (the plugin flag is unused when linking).
  - `/usr/lib/koval/swarog/as/as` is `swarog-as`, first on `PATH` in a SWARog build, and the wrappers
    send `.s` and `.S` files through it ([assembly.md](assembly.md)). `assembler_sha256` in the manifest
    is part of the cache key.
  - `/etc/koval/swarog.json` records the SWARog version, commit, `git archive`
    sha256, the LLVM version and package, the plugin's sha256 and the smoke-test
    result.
- Output: `koval-c-swarog-<commit12>-trixie.squashfs`, with `.sha256`, `.packages`,
  `.swarog.json` and `.keys` files. Every image gets a new name, and an existing
  file is never overwritten. The coordinator or owner installs the image and
  switches `KOVAL_FC_ROOTFS_C`.

**Why a wrapper and not only `CFLAGS`.** Plain Makefiles that set `CFLAGS = ...` and
CMake projects that overwrite `CMAKE_C_FLAGS` drop flags from the environment. A
compiler named by `CC`/`CXX` reaches every compilation that honours them. Putting
the plugin flag in `CFLAGS` as well would load the plugin twice, so it is only in
the wrapper. A project that hard-codes `gcc` escapes both approaches. The host scan
(section 4) catches that case.

## 2. When SWARog is applied

```toml
[swarog]
enable = "auto"            # or "scan", true, false; default without a table: C/C++ "auto", Rust "scan"
on_violation = "error"     # default (all modes); "warn" accepts out-of-target binaries with a warning
allow = []                 # opt-ins: rtm-abort, clflush-nop, rdtscp-lfence, rdseed-getrandom, aes-table, fma-unfused
x87 = "fast"               # "fast" (default: warn) or "exact" (32-bit float rounding via store/load)
```

| `enable` | Build | Host ISA scan | Binaries outside the target |
|---|---|---|---|
| `"scan"` (default for Rust without a `[swarog]` table) | as before SWARog, never rebuilt | yes | kept, with a warning |
| `false` | as before SWARog (gcc unless PGO or `CC`) | none | not checked (the behaviour before step 2) |
| `"auto"` (default for C/C++ and for any `[swarog]` table) | as before; **rebuilt once with SWARog** only if the scan finds instructions the target lacks | yes | SWARog build clean: it is the artifact. Otherwise `KV-B0002`, or the plain build with a warning when `on_violation = "warn"` |
| `true` | clang + SWARog from the start | yes | `KV-B0002` unless `on_violation = "warn"` |

The scan runs whenever the target is x86, whatever the profile names above the
baseline; the build host's architecture stands for a job without `target`. For
a profile with an empty feature list the pass gets `+sse2` (`-sse2` for
`i686`), because the Rust wrapper refuses an empty list. A job that was not
scanned, or whose result held no x86 code the scan could read, has
`build_metadata.isa_scan = {"status": "not_run", "reason": "..."}`; one whose
result was only partly decoded, or holds scripts, archives or other files that
can be run and that the scan does not read (`swarog.unread` lists every unread
file), has `"status": "incomplete"`. A
profile of an ARM CPU for an x86 build permits nothing above the baseline.

The rule is simple and predictable: **auto never changes a build that already fits
the target.** The task suggested "auto = always run the pass, it is a no-op where the
target has the feature". That is not true in two ways, so it was not adopted:

1. SWARog rewrites the target features of every function, including functions
   compiled with `__attribute__((target("avx2")))` behind a CPUID dispatch. An
   intrinsic without a lowering (about 1000 AVX-512 ones then; far fewer since stage 5B) is then a hard error, so
   multi-variant code such as ggml's would stop building.
2. The plugin needs clang, so "always" would switch every C build from gcc to
   clang. That changes documented results: the llama.cpp measurement in
   `archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md` is a gcc 14.2 build.

The cost of `auto` is a second VM build, only for projects whose first build does not
fit the target. PGO jobs are not rebuilt under `auto`: the instrumented and the
optimized build must use the same compiler, so use `enable = true` for them.

**A rebuild that does not finish.** If the second build never reports an exit
status (time limit, the VM did not start, a server error), this is not a result
of the project. `warn` (and `error` when only static libraries do not fit)
returns the plain build with `rebuild_failed` in the metadata and a warning,
and does not cache it; otherwise the job fails with `KV-B0002` and says that
the rebuild did not happen. There is no retry inside the job.

**Behaviour change.** Before this step, a C/C++ build with instructions the target
lacks was returned silently (and crashed with SIGILL on the target). Now it fails with
`KV-B0002` when SWARog cannot fix it. Since 2026-12-22 the scan accepts instructions
proven to run only after a CPUID test (section 8.6); what it cannot prove still needs
`on_violation = "warn"` or the deprecated `[[swarog.exception]]`. The default stays
`"error"` (see [Open decisions](#open-decisions-owner)).

**Opt-ins come only from `[swarog] allow`.** `koval.toml` `env` can set no `SWAROG_*`
variable and no `KOVAL_SWAROG` (`is_blocked_env`, tested). The opt-ins are validated
against the six the pass knows.

**Numeric results.** Lowerings are exact by default. FMA is lowered through an exact
software fused multiply-add (f32 with SSE2: round to odd in double; otherwise an integer helper)
with the SDM's NaN rules, never `a*b+c` (unless the project lists the opt-in `fma-unfused`). Every SWARog
build adds `-ffp-contract=off` (unless the project chose a mode), so clang does not
contract `a*b+c` differently from gcc. Known inexact cases, as listed in
`plugins/swarog/README.md`:

- The FMA lowering of `double`, and of `float` on a target without SSE2, always
  rounds to nearest even (MXCSR.RC is ignored) and does not model MXCSR.DAZ.
  `float` with SSE2 follows MXCSR. AVX-512 forms with an embedded rounding mode
  are rounded by that mode.
- Exception flags are not reproduced.
- NaN payloads of `dpps` are outside the exactness claim.
- The opt-ins (`aes-table` is not constant time; `fma-unfused` rounds twice, so
  results differ from FMA hardware, also in NaN bits; `rtm-abort`, `clflush-nop` and
  `rdtscp-lfence` approximate behaviour) are only applied when listed in `allow`,
  and the pass prints a warning for each use.

## 3. Flags and the target

- **Make.** For plain Makefiles the guest also passes `CC=...` and `CXX=...` on make's
  command line, where they override a Makefile's own `CC = gcc`. Koval's link
  flags go there too, as `LDFLAGS` after the Makefile's own value
  (`docs/koval-toml.md`). CMake and autotools
  read `CC`/`CXX` from the environment at configure time.
- **Guest environment of a SWARog build:**
  - `KOVAL_SWAROG=1`.
  - `CC=/usr/lib/koval/swarog/bin/cc` and `CXX=.../c++`.
  - `SWAROG_TARGET_CPU=x86-64` and `SWAROG_TARGET_FEATURES=+f1,+f2,...`.
  - `SWAROG_ALLOW` (only when `allow` is non-empty).
  - `SWAROG_X87=exact` (only when `x87 = "exact"`).

  The guest script sets `SWAROG_REPORT` itself. `CFLAGS`, `CXXFLAGS` and `LDFLAGS`
  stay what they were (the default `-m` set from the profile and the rules), plus
  `-ffp-contract=off`. CMake, autotools and Makefiles all pick up `CC`/`CXX` from the
  environment.
- **Feature set** (`swarog::target_features`):
  - It starts from the `hwdefaults` features, the same set that becomes the
    `-m` flags, in LLVM spelling: `bmi1` becomes `bmi` and `pclmulqdq` becomes
    `pclmul`. With the hwdefaults spelling, LLVM would ignore the feature and SWARog
    would lower BMI and PCLMUL that the target has.
  - It adds the system and newer SIMD features the profile reports but `hwdefaults`
    does not turn into `-m` flags: `rdrnd`, `rdseed`, `xsave*`, `fsgsbase`, `cx16`,
    `sahf`, `adx`, `clflushopt`, `clwb`, `rtm`, `prfchw`, `rdpid`, `movdir*`,
    `invpcid`, `gfni`, `vaes`, `vpclmulqdq`, `avxvnni` and the AVX-512 extensions.
    Each is added only when its prerequisites are present.
  - Why the superset: the pass must know everything the CPU can execute, so that
    for example `_rdrand32_step` on an Ivy Bridge stays native instead of hitting
    the system call of [SWARog Runtime](runtime.md). The `-m` set, which is what the compiler is asked to use,
    does not change.
- **Pass position.** The pass runs at pipeline start (`registerPipelineStartEPCallback`),
  at -O0 and at -O2. Both levels are covered by SWARog's own tests and by the image
  smoke test. With `-flto` it runs in the pre-link compile.

## 4. Verification after the build

The guest is untrusted: the build runs project code as root in the VM. The verdict
therefore comes from the **host**:

- `swarog::scan_elf` decodes every executable section of every returned ELF file
  with `iced-x86`, a pure-Rust decoder (MIT licence). Each instruction's CPUID
  features are compared with the profile's flags.
- No external disassembler runs on the untrusted binary. ELF parsing is
  bounds-checked. Files that are not x86 ELF are skipped; one that cannot be read in full or is
  over 512 MiB fails the scan (`docs/swarog-doctor.md`).
- Baseline x86-64 is always allowed, and so are hint-space encodings that execute
  as NOPs on older CPUs (`endbr64`, CET shadow-stack hints, bnd and xacquire
  prefixes).
- `tzcnt` (F3 0F BC) on a target without BMI1 is counted separately and not as a
  violation, as `check-isa.sh` does: LLVM emits it as `rep bsf`. It runs as `bsf`,
  which differs from `tzcnt` in the value for input 0 and in the flags ZF and CF also
  for other inputs ([guarantees.md](guarantees.md)). `lzcnt` without LZCNT is a violation, because it runs as `bsr`
  and gives a different result.
- Violations are counted per mnemonic. The first 20 are listed with their address,
  instruction, the missing feature and the enclosing function (from `.symtab`).
- Instructions proven to run only after a CPUID test of the feature they need are not
  violations (`core/server/src/isaguard.rs`, `docs/swarog-doctor.md`; since 2026-12-22).
- Errors start with a stable code (`clients/client/src/error.rs`, `koval explain`):
  - `KV-B0002 isa_violation`: binaries outside the target.
  - `KV-B0003 swarog_failed`: SWARog cannot be applied (no plugin in the image, or
    the project sets `CC`) or refused an intrinsic. A failed SWARog build whose log
    contains `swarog:` lines gets this code.

Blind spots: the scan is a linear sweep, so data inside `.text` can decode as
anything; bytes that are no instruction are counted as `undecodable`. Those that
control flow reaches (`undecodable_reached`) mean that the file was not fully
checked: the job fails under `on_violation = "error"`, warns otherwise, and no
rebuild is tried for it. In object files they are only counted. Shared libraries the binary loads
at run time are not scanned. Only files the job returns are scanned.

## 5. Metadata and the cache key

- **Pass report.** `SWAROG_REPORT=<dir>` (also `-swarog-report=<dir>`) makes the pass
  write one JSON file per module, so parallel compilations never share a file
  (`O_EXCL`, `<pid>-<n>.json`). A failed write is a fatal error. Contents:
  - `schema`, `swarog` (version, 0.5), `commit`, `llvm`, `source`, `target_cpu`,
    `target_features` and `allow`.
  - Per user function: `intrinsics` (`intrinsic`, `action` = `lowered` /
    `lowered-optin:<key>` / `native`, `count`) and `dropped_features` (ISA features
    removed from the function). Header wrappers are folded into their callers.
  - Optional `x87` object (present when x87 arithmetic affected the module or
    `SWAROG_X87=exact` ran): `mode` (`"fast"` or `"exact"`), `types` (sorted array
    of unrounded types, `"float"` and/or `"double"`), `float_exact` (boolean),
    `double_exact` (boolean, currently always `false`). Aggregated by the server
    into `build_metadata.swarog.guest_report.x87`.
- **Getting the reports out.** The guest copies them to `$OUT/.koval-swarog/`. The
  extractor brings them out with the outputs. They are not packed into the artifact.
- **Reading the reports.** The host reads them with limits: 20000 files, 4 MiB
  each, 64 MiB in total, strict schema. It aggregates them as **guest claims**
  (`guest_report`); they never decide whether a build passes or fails.
- **Job metadata** (new column `jobs.build_metadata_json`) is returned by
  `GET /build/{id}/status` as `build_metadata`:

  ```json
  {"schema": 1, "swarog": {
     "policy": {"enable": "auto", "allow": [], "on_violation": "error"},
     "applied": true, "decision": "auto: ... rebuilt with SWARog, scan clean",
     "plugin": {"swarog_version": "0.5", "commit": "...", "llvm_version": "19.1.7", "plugin_sha256": "...", ...},
     "target_cpu": "x86-64", "target_features": ["aes", "avx", ...],
     "scan": [{"file": "avx2_demo", "instructions": 1234, "outside": 0, ...}],
     "scan_without_swarog": [{"outside": 25, "by_mnemonic": {"vpermd": 1, ...}, ...}],
     "guest_report": {"modules": 3, "intrinsics": [{"intrinsic": "llvm.x86.avx2.permd", "action": "lowered", "count": 1}, ...]},
     "warnings": []}}
  ```

  - `plugin` comes from the image manifest, which the host reads out of the
    squashfs with `unsquashfs -cat`. The image is trusted. Nothing here comes from
    the guest. With the plugin package it comes from its `data/passes.json`, whose
    digest is signed, and `package` names the package.
  - When SWARog was applied, the same document is also packed into the artifact as
    `koval-swarog.json`. A build output file with
    that name is refused, also when SWARog was not applied.
  - A cache hit carries the metadata of the original job.
  - A job with `rebuild_failed` is not entered into the cache.
- **Cache key.** the key has a `swarog` field (since `CACHE_KEY_VERSION` 4): the policy,
  the opt-ins, the target features, any `CC`/`CXX` override and the plugin identity
  (version, commit, LLVM, sha256). The image digest was already in the key. With the
  plugin package its digest is in it too.

## 6. Tests

- **Unit tests, `core/server/src/swarog.rs`:** policy parsing and refusals, the Ivy Bridge
  and Haswell feature sets in LLVM spelling, the plan and cache string (every input
  changes the string), and the scanner on handmade ELF files (AVX2 on Ivy Bridge
  with the function named, tzcnt and lzcnt, non-ELF and truncated files). Also report
  aggregation with limits.
- **Other unit tests:** the `SWAROG_*` env block (`forge.rs`), the cache key
  (`cache.rs`) and the cache hit carrying the metadata (`worker.rs`).
- **SWARog:** `optin` group checks for the report at -O0 and -O2, and a hard error
  when the report directory is not writable.
- **VM end to end** (`worker.rs`, `test_build_c_swarog_in_vm`, behind `KOVAL_TEST_FC=1`):
  the `cmake-avx2` fixture, an AVX2 kernel compiled with `-mavx2` and with no
  fallback, built for an Ivy Bridge profile. Results are in section 7.

## 7. Results

**End to end, 2026-12-18.** The host is the Ivy Bridge i5 (AVX, no AVX2).
`test_build_c_swarog_in_vm` ran in direct-dev mode with:

- the real probe profile of this machine (`KOVAL_TEST_PROFILE`);
- the Koval 6.18 kernel and the image `koval-c-swarog-dc3afb0d81fb-trixie.squashfs`
  (sha256 `8f12c21e...7964a`).

The flags the profile gives are `-msse3 -mssse3 -msse4.1 -msse4.2 -mpopcnt -mavx
-mf16c -maes -mpclmul -mtune=generic`. The fixture adds `-mavx2` to its kernel.
1 test passed in 15.4 s.

| Case | Result |
|---|---|
| `auto` (default) | The plain gcc build has 13 instructions outside the target (`vextracti128`, `vpaddd` x3, `vpbroadcastd`, `vpermd`, `vpmaxsd`, `vpshufb`, `vpslld`, `vpsllvd`, `vpsrad`, `vpsubd`, `vpxor`), so it is rebuilt with SWARog. `check-isa.sh ivb` on the SWARog binary: 266 instructions, 0 outside Ivy Bridge. The run prints `avx2_demo simd=09b6ca9d scalar=09b6ca9d match` (output equal to the scalar reference, exit 0). Guest report: `llvm.x86.avx2.permd`, `pshuf.b`, `psllv.d.256`, `psrai.d` lowered, 1 each; the other AVX2 operations are generic IR in clang 19 and were legalized by LLVM for AVX after the feature rewrite |
| `enable = true` | Same binary, same scan, same output and the same lowered list |
| `enable = false` (negative) | gcc build: `check-isa.sh`: 217 instructions, 13 outside Ivy Bridge; running it on this machine dies with SIGILL (exit 132) |
| `auto` with the project's `CC=gcc` (negative) | Fails: `KV-B0002: the binaries contain instructions the target CPU cannot execute, and SWARog could not fix that (koval.toml sets CC itself; ...)`, followed by `0x1369 vpbroadcastd ymm5,xmm5 needs avx2 in kernel_avx2` and more |
| same with `on_violation = "warn"` | The AVX2 build is returned with a warning in the metadata; SIGILL when run |

The existing C VM test (`test_build_c_fixtures_in_vm`: cmake-simd, make-cpp) also
passes on the new image.

**In the image build** (Debian's shared libLLVM 19, not the release binaries the port
was tested with): the plugin loads into Debian's clang-19, and the smoke test passed
at -O0 and -O2. SWARog's `ctest` without SDE passed 13/13; the mutation test is not
run there.

**SWARog test suite after the report change:**

- LLVM 19.1.7 (release binaries) with Intel SDE 10.17: `ctest` 14/14, mutation
  test included.
- LLVM 18.1.3 and 23.1.8 without SDE: `ctest` 14/14 each.
- The `optin` group has 3 new report checks.

**Koval:** `cargo test --workspace` passes (server: 227 tests, VM tests skipped
without `KOVAL_TEST_FC`), and `cargo clippy --workspace --all-targets -D warnings`
is clean.

## 8. Rust builds

Dated 2026-12-19. Code: `plugins/swarog/rustc-wrapper/` (the `RUSTC_WRAPPER`),
`plugins/rust/guest-build-rust.sh`, `plugins/rust/build-rust-image.sh` and
`swarog-rust-in-image.sh`, `core/server/src/worker.rs` (`run_rust_in_vm`).

### 8.1 The same policy

`build_checked` in `worker.rs` runs the policy of section 2 for both backends: the same
`[swarog]` table, host scan, exceptions, `KV-B0002`/`KV-B0003`/`KV-B0004`, metadata,
`koval-swarog.json` and cache string. Only the function that runs one build differs.
Dependencies are fetched once, also when a project is built twice.

**Behaviour change.** Rust builds for x86 were not scanned before. Since 2026-12-19 a
Rust project without a `[swarog]` table gets `enable = "scan"`: the build is returned
and instructions above the target give a warning. With a `[swarog]` table the policy
above applies; without the plugin in the image `enable = true` fails with `KV-B0003`
and an out-of-target build under `"auto"` with `KV-B0002`.

Without a VM (`KOVAL_SANDBOX=host-unsafe-dev`) there is no plugin and no scan
(the job's `build_metadata.isa_scan` says so);
`enable = true` is then an error.

### 8.2 How the plugin is loaded

rustc loads a pass plugin only through the unstable `-Z llvm-plugins`. In a SWARog build
the guest script sets `RUSTC_WRAPPER` to `/usr/lib/koval/swarog/bin/swarog-rustc`, which
runs a target crate as

```text
RUSTC_BOOTSTRAP=<crate name> rustc ... -Z llvm-plugins=<plugin> -Z allow-features=
```

- **Which crates.** Only invocations with `--target` that emit machine code (`--emit`
  with `link`, `obj` or `asm`) and are not proc-macros. The server always passes
  `--target` to cargo in a SWARog build (the image's own triple when the job names none);
  cargo then gives `--target` to target crates only, never to build scripts, proc-macros
  or their dependencies. Those, and all queries and metadata-only probes, run unchanged.
- **The compiler stays stable.** `RUSTC_BOOTSTRAP` names the one crate being compiled,
  never `1`, and an inherited value is removed. The empty `-Z allow-features=` keeps
  `#![feature]` refused (E0725), so a crate cannot see a different language than without
  SWARog. A `-Z` option from the project is refused, as on any stable rustc.
- **Incremental compilation is off** (`CARGO_INCREMENTAL=0`, and the wrapper removes
  `-C incremental`): the pass's settings are not part of rustc's incremental hash, so a
  reused object could have been made for another target.
- `-C no-prepopulate-passes` is refused, because rustc then does not run plugins.
- **Pass position**: the start of the pipeline, as with clang, before inlining, at every
  `opt-level` and with LTO (in the per-crate compile).

### 8.3 What a project cannot change

- `koval.toml` `env` cannot set `RUSTC*`, `CARGO_*` (except the job count and profile
  settings), `SWAROG_*` or `KOVAL_SWAROG*` (`is_blocked_env`).
- `.cargo/config.toml`: the guest script sets `RUSTC`, `RUSTC_WRAPPER` and an empty
  `RUSTC_WORKSPACE_WRAPPER` in the environment, which cargo prefers to `build.rustc`,
  `build.rustc-wrapper` and `build.rustc-workspace-wrapper`. The wrapper also refuses to
  run a compiler other than the image's.
- `[env]` in `.cargo/config.toml` and `cargo:rustc-env=` from a dependency's build script
  do reach rustc's environment. The wrapper therefore drops every inherited `SWAROG_*`
  variable and reads the settings from the read-only control disk, as data, with a fixed
  list of keys.
- The same variables reach build scripts, and from there gcc and `as`. The `as` that is first on
  `PATH` is the wrapper under another name and does the same before it starts `swarog-as`
  ([assembly.md](assembly.md)). A `PATH` in `[env]` can go around it; then the host scan finds what is left.

This protects the settings from mistakes and from ordinary project configuration. The
build runs project code as root in the VM, so it is not a security boundary: the verdict
on a binary is still the host scan's.

### 8.4 The plugin in the Rust image

- rustc has its own LLVM: a fork, linked as `libLLVM.so.23.1-rust-1.100.1-stable`. The
  plugin is compiled inside the image against the headers of exactly that LLVM, the
  `src/llvm-project` tree in the release's source tarball. The tarball's sha256 comes from
  the channel manifest whose signature the script already verifies, and its
  `git-commit-hash` must equal the one `rustc -vV` prints. Only the headers and the
  generated intrinsic tables are built, not LLVM itself.
- Checked during the image build: the version string in the headers, that rustc's LLVM
  has no ABI-breaking checks (as in our headers), and that the plugin links no LLVM
  library of its own.
- **Smoke test**: the `avx2-demo` fixture is built with cargo through the wrapper at
  `opt-level` 0 and 3 for Ivy Bridge features. The plain build must contain AVX2. The
  SWARog build must have 0 instructions outside Ivy Bridge, report
  `llvm.x86.avx2.permd` and `pshuf.b` as lowered, and give the scalar result.
  `#![feature]` must be refused. Any failure stops the image build.
- SWARog's `ctest` is not run here: it needs a clang of the same LLVM. The plugin source
  is tested with the upstream LLVM 23 release.
- **`swarog-as`** is built in the image against Debian's LLVM 19 (`llvm-19-dev`), because rustc's LLVM
  has no library to link with there. It replaces instructions in assembly files and has nothing to do with
  the code rustc makes. `llvm-19-dev` and what came with it are purged at the end, so that a crate does
  not find their libraries. The smoke test assembles by `as` and `gcc`, 64-bit and 32-bit, with
  variables in the environment that must change nothing. Its reports name LLVM 19, those of the pass rustc's.
- `/etc/koval/swarog.json` has the fields of section 1 plus the wrapper's sha256. Both it and
  `assembler_sha256` (`swarog-as` and its launcher) are part of the plugin identity in the cache key.

### 8.5 The precompiled standard library

`core`, `alloc` and `std` come precompiled with the toolchain and do not pass through
SWARog. What that means:

- **Intrinsics of the project are lowered.** The functions of `core::arch` are
  `#[inline]`: they are compiled into the crate that calls them, where the plugin sees
  them. The same holds for generic and `#[inline]` functions of `std`.
- **The precompiled part is x86-64 baseline code** and runs on every x86-64 CPU. Leaving
  it alone is correct; it is only not optimised for the target (as in any Rust build).
- **Exceptions to that**, found by disassembling the 1.100.1 libraries: `std_detect` and
  `compiler_builtins` contain `xgetbv`, and `compiler_builtins` contains FMA and FMA4
  versions of `fma`/`fmaf`. All run only after a CPUID check. The linker keeps them only
  when they are used, but then the scan reports them and a SWARog rebuild cannot remove
  them:
  - A program that calls `f32::mul_add` or `f64::mul_add` on a target without FMA gets
    `vfmadd213ss`, `vfmaddss` and so on in `fmaf_with_fma` and its siblings. The
    scan proves the guard of the FMA versions but not of the FMA4 ones (they are
    chosen through a function pointer), so it still needs an exception for `fma4`.
  - A program that uses `is_x86_feature_detected!` on a CPU without XSAVE (before Sandy
    Bridge) gets one `xgetbv`. Its guard is proven; nothing is needed.
- A rebuild of `std` with the plugin (`-Z build-std`) is not used: it needs the library
  sources and more unstable flags, and gains nothing for x86-64 targets.

### 8.6 Code behind `is_x86_feature_detected!`

The pass does not recognise a CPUID check; the scan does, when it can prove it
(`swarog doctor` guard level 2, `docs/swarog-doctor.md`, section "The server's
host scan"). A Rust project without a `[swarog]` table is still only warned
(`"scan"`, owner decision 2026-12-19), and the warning says whether SWARog can help and how to switch it on (`build_metadata.swarog.hint`, owner decision 2026-12-24); the rest of this section applies to
projects that choose `"auto"` or `true`.


- **Intrinsics with a lowering** (for example AVX2 in `memchr`) are lowered. The check
  still asks the real CPU, so the lowered branch is simply never taken.
- **Intrinsics without a lowering** (`movdiri`, memory protection keys, `xgetbv` on a target without XSAVE; AMX in a 32-bit program)
  are a hard error, even when the code would never run. Under `enable = true` the build
  fails with `KV-B0003`; under `auto` with `KV-B0002`, which quotes the refusal. This
  affects crates with such a path, and on targets without XSAVE everything that uses
  RustCrypto's `cpufeatures`.
- **A proven guard needs nothing** under `enable = "auto"`: the plain build is
  accepted and not rebuilt. What cannot be proven needs
  `[[swarog.exception]]` (deprecated, `docs/koval-toml.md`). Neither stops the
  pass from refusing an intrinsic, so under `enable = true` such code still
  fails.

### 8.7 Other limits

- C code compiled by a build script (the `cc` crate) is built by the image's gcc without
  the pass. What gcc writes, and the `.s` and `.S` files of crates, go through `swarog-as`, which replaces
  single instructions ([assembly.md](assembly.md)); AVX code there stays. Known limits in
  practice: the Montgomery files of `ring` are refused (raw bytes, `.cfi_escape`, a `jrcxz` that
  no longer reaches).
- Of `asm!` only blocks of one instruction from a list are replaced
  ([assembly.md](assembly.md#inline-assembly)); other blocks and `global_asm!` stay. This includes the few
  `core::arch` functions written with `asm!`, such as `_mm256_stream_load_si256`. The host
  scan covers all of them.
- 32-bit targets (`i686-*`) take the same path, with `SWAROG_TARGET_CPU=pentium-m` (`i686` without SSE2); SWARog's
  lowering has not been tested with rustc there. They are scanned also when the profile has nothing above SSE2.
- PGO jobs are not rebuilt under an explicit `auto`, so one with CPUID-guarded AVX2 in a dependency
  fails with `KV-B0002` on a target without AVX2. `enable = true` uses the plugin in both
  builds. This has not been tested in a VM for Rust.
- The wrapper depends on an unstable flag. The target design (a rustc that loads the
  plugin itself, roadmap step 4) removes it.

### 8.8 Tests and results

- **Unit tests** of the wrapper's decision (`cargo test -p koval-swarog-rustc`): target
  crate, host crate, build script, proc-macro, crate names, queries and probes, refused
  options, incremental, argument files, settings.
- **VM end to end** (`test_build_rust_swarog_in_vm`, behind `KOVAL_TEST_FC=1`): the
  `avx2-demo` fixture, an AVX2 kernel without a fallback. Its build script and its
  proc-macro contain an AVX-512 intrinsic SWARog cannot lower, so the build fails if the
  plugin is ever loaded for them.

**End to end, 2026-12-19.** Host: the Ivy Bridge i5 of section 7 and its probe profile,
direct-dev mode, an image built by the script above from commit `e81cec3b30de`
(sha256 `be985302...de3c8`). The 8 cases passed (at that time `auto` was also the default without a table):

| Case | Result |
|---|---|
| `auto` | The plain build has 7 instructions outside the target (`vpaddd`, `vpbroadcastd`, `vpermd`, `vpmaxsd`, `vpshufb`, `vpsllvd`, `vpsrad`), so it is rebuilt. SWARog build: 63284 instructions, 0 outside Ivy Bridge; `simd=36ad0073 scalar=36ad0073 match`. Lowered: `llvm.x86.avx2.permd`, `pshuf.b`, `psllv.d.256` |
| `enable = true` | Same scan, output and lowered list |
| `enable = false` (negative) | 7 instructions outside, SIGILL on this machine |
| `auto` with an exception for `avx2` | The plain build is returned, with a warning in the metadata |
| `auto`, image without the plugin | `KV-B0002` |
| `enable = true` with `-C no-prepopulate-passes` | `KV-B0003` |
| Project replaces `rustc` and both wrappers in `.cargo/config.toml`, `enable = false` (control) | The project's wrapper runs, as intended by the control |
| The same project, `enable = true` | The project's wrapper does not run; same result as `enable = true`; the target and opt-ins in the reports are the server's |

**Assembly files, `test_build_rust_assembly_in_vm`** (2026-12-26): the `asm-demo` fixture compiles a `.S` file
in three ways (`cc`, the target's gcc, `as`), for an Ivy Bridge and, as `i686-unknown-linux-musl`, for a CPU with
SSE2 only; with variables in `.cargo/config.toml` that try to change the settings; and with an AVX2 instruction,
which must fail with its file and line.

The other VM tests (C fixtures, C/C++ SWARog, vendored Rust crate, hardware flags, time
travel) pass with the same server code.

**Mutation check.** With the `--target` condition removed from the wrapper, 3 of its 11
unit tests fail, and a cargo build of the fixture fails because the pass refuses the
AVX-512 intrinsic in the build script. Removing the proc-macro, `--emit`,
`RUSTC_BOOTSTRAP` or incremental handling fails one unit test each.

**A real dependency graph** (on the host, wrapper and plugin built the same way): regex,
memchr, aho-corasick, crc32fast, sha2, simd-adler32 and anyhow for Ivy Bridge. The plain
build has 582 instructions outside the target (AVX2, SHA, AVX-512, VPCLMULQDQ), the
SWARog build 0. The program's output is the same, and two SWARog builds in different
target directories are byte-identical.

## Open decisions (owner)

- Whether `on_violation` should default to `"warn"` under `auto`, so that
  CPUID-dispatch projects that built before keep building. The current default is
  `"error"`, as specified. **Decided (2026-12-18): the default stays `"error"`.**
  CPUID-guarded code is accepted per file with `[[swarog.exception]]`, which needs a
  `reason` and an `until` (a date or a roadmap item, here "swarog doctor guard
  detection, Binary insight item 1"); see `docs/koval-toml.md`.
- **Superseded (2026-12-21): guard detection replaces the exception.** The scan
  accepts proven CPUID guards; `[[swarog.exception]]` is deprecated and kept for
  what cannot be proven.
- **Decided (2026-12-19): Rust projects without a `[swarog]` table get `enable = "scan"`**
  (warnings only; proven guards are no longer warned about since 2026-12-22). Same-as-C/C++ would have failed or rebuilt crates whose fast paths sit
  behind `is_x86_feature_detected!` and which work today. To be revisited when the scan
  recognises CPUID guards.
- PGO jobs under `auto` are not rebuilt with SWARog.
- The scan covers the returned files only. Statically linked third-party archives
  are included because they are in the binary; dynamically loaded libraries are not.
- `x86-64` + explicit features as the SWARog target: KHP has no CPU model name in
  LLVM spelling. A `-march`-style name would let LLVM's scheduling model match the
  CPU; `-mtune=generic` is what Koval uses today anyway.
