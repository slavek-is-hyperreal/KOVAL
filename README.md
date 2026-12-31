[Polski](README.pl.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo/koval-dark.svg">
  <img alt="KOVAL: a hammer strikes an anvil and sparks fly" src="docs/brand/logo/koval-light.svg" width="260">
</picture>

**KOVAL measures your Linux computer and builds programs from source for its exact processor.** When a program asks for processor instructions your computer does not have, SWARog puts others in their place with the same results, or it stops and tells you which one is missing.

No release yet, and no public server. This branch is the next version in development; everything here can be read and built from source under the MIT licence.

<img alt="An Eee PC netbook running Microsoft bitnet.cpp compiled with SWARog: 900 MHz Celeron M processor, 989 MB of memory, the prompt continued by the model, 20 tokens at 7.5 s per token in 2 minutes 51 seconds." src="site/img/blog/eee-pc-bitnet.jpg" width="480">

A 900 MHz Celeron M without SSE3 and with 1 GB of memory ran Microsoft's `bitnet.cpp` (compiled for AVX2) without changing a line of its source. SWARog replaced instructions in 1,794 places; in two 64-token runs the output matched a Core i5 byte for byte. At about 7.5 seconds per token it is too slow for chat, and this binary was built by hand, not through the KOVAL server. [Read the post.](site/blog/posts/2026-12-23-llm-computer-at-home/en.md)

**Where to go next:**
[I have an old computer](#i-have-an-old-computer) ·
[I publish programs](#i-publish-programs) ·
[I want my own build server](#i-want-my-own-build-server) ·
[Full status and details](docs/status.md)

---

## I have an old computer

<img alt="Regi, a tired processor mascot with yellow replacement teeth on red paper" src="docs/brand/mascot/png/replaced-sheet-480.png" width="96" align="right">

**SWARog** (`plugins/swarog/`) is a deterministic LLVM pass that replaces x86 SIMD intrinsics (AVX2, AVX, SSE4, SSE3, BMI, AES-NI, SHA, and most of AVX-512) with instructions an older CPU can run, without rewriting source code. On this branch `swarog-as` also replaces 94 general-purpose and SSE3–SSE4.2 instructions in `.s`/`.S` assembly files of C, C++ and Rust projects ([assembly.md](plugins/swarog/docs/assembly.md)). It needs freshly built images.

**Shortest way to try it** (needs LLVM 18/19/23 dev packages, CMake 3.16+, a C++17 compiler, Python 3, `objdump`):

```bash
cd plugins/swarog
cmake -S . -B build-llvm18 -DLLVM_DIR=/usr/lib/llvm-18/lib/cmake/llvm
cmake --build build-llvm18

SWAROG_TARGET_CPU=ivybridge clang-18 -O2 -mavx2 \
  -fpass-plugin=build-llvm18/SWARogLower-llvm18.so -c kernel.c
```

With LLVM 19 or 23, build against that LLVM and use its `clang` and plugin (`SWARogLower-llvm19.so` / `SWARogLower-llvm23.so`). For Rust, go through bitcode with `opt` and `llc` ([plugins/swarog/README.md](plugins/swarog/README.md#how-it-works)).

**Limits:**
- x86 only; `swarog-as` does not replace AVX/AVX-512 in `.s`/`.S` files, inline assembly, or `nasm`/`yasm`. Inline assembly is in progress.
- FP16 arithmetic is replaced, and AMX in 64-bit Linux programs, both with newly built images; AVX512ER and most of AVX10.2 are refused.
- Lowered instructions are larger and slower than native ones; approximations need an explicit opt-in (`SWAROG_ALLOW`).
- Tested on LLVM 18, 19 and 23 only. Details: [plugins/swarog/README.md](plugins/swarog/README.md).

---

## I publish programs

**`swarog doctor`** finds instructions in a finished x86 ELF binary (and its shared libraries) that a chosen target CPU cannot run, classifies them with SWARog's rules, and checks with static data-flow analysis whether each site sits behind a CPUID or `ifunc` guard.

**Shortest way to try it** (needs Rust/Cargo):

```bash
cargo build -p swarog-doctor
target/debug/swarog doctor path/to/binary --target x86-64-v2
```

Add `--json` for machine-readable output, `--no-closure` to skip shared libraries, or pass a KOVAL hardware profile `.json` instead of a CPU name.

In GitHub Actions, [`action/doctor`](action/doctor/README.md) wraps `swarog doctor` (in this repository, not released yet; first run compiles it with `cargo`).

**Limits:**
- Static analysis only; no core files, source or IR input, no confirming Intel SDE run yet.
- Guard proofs are x86-64 only. 32-bit binaries and static libraries are never proven.
- Dispatch tables, heap/exported feature flags (such as OpenSSL's) and cross-module `ifunc` resolvers report `unknown`.
- Default `fail-on: unguarded` lets `unknown` sites pass with a warning; pick `fail-on: unknown` for a stricter check. Details: [docs/swarog-doctor.md](docs/swarog-doctor.md).

---

## I want my own build server

<img alt="Regi, a tired processor mascot with a tape measure across its mouth on orange paper" src="docs/brand/mascot/png/measuring-sheet-480.png" width="96" align="right">

**KOVAL** separates hardware measurement from compilation. `koval-probe` measures the target machine; the server turns that profile into compiler flags, builds Rust or C/C++ in a jailed Firecracker microVM with no network, and returns a binary for that exact machine. This branch adds `[[fetch]]`, recipes (`--recipe`), suggested build options, an append-only event log (`koval log`), one-time install codes (`koval install-code`), and `KOVAL_ROLE_MAP` for any OIDC provider.

**Shortest way to try it** (Linux x86-64 with KVM, systemd, `rustup`, `git` 2.37+, and Docker with Compose unless you use your own OIDC provider):

```bash
deploy/setup.sh --check    # looks around, changes nothing
deploy/setup.sh            # shows its plan before changing anything
```

**Limits:**
- **No prebuilt guest kernel or images are published.** Build them yourself with `core/sandbox/kernel/build.sh`, `plugins/rust/build-rust-image.sh` and `plugins/c/build-c-image.sh` ([docs/install.md](docs/install.md#guest-kernel-and-images)). Without them the server starts, but no build runs.
- An OpenID Connect identity provider is required; there are no legacy API tokens.
- Rust needs `Cargo.lock` and crates.io only. C/C++ builds fetch declared `[[fetch]]` sources and opted-in git submodules before the VM starts; no Meson.
- Several new parts are **in progress** (not connected end to end): KOVAL Guard, the computer second factor, dangerous-act approvals, server plugin loading, and access-request forms ([docs/status.md](docs/status.md#status)).

<details>
<summary>Quick commands after setting up a server (CLI and manual build)</summary>

```bash
# Manual build (full steps in docs/install.md and docs/deployment-firecracker.md)
cargo build --release --locked -p server -p koval-cli
sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64
sudo KOVAL_FETCH_SYSROOT=/usr/local/lib/koval/rust-1.101.0 \
     deploy/systemd/install-service.sh target/release/server

# Client commands
koval config set-server http://127.0.0.1:8090
koval login
koval build https://github.com/you/my-project --output out --wait
koval build https://github.com/you/my-project --recipe my-recipe.toml --wait
koval log
```

For another machine, run `koval probe --save machine.json` there, then `koval build <url> --profile machine.json --output out`. Development without the sandbox (Rust only, never for untrusted code): `KOVAL_SANDBOX=host-unsafe-dev cargo run -p server` (port 8080; Docker Compose uses 8731 and does not configure Firecracker). Full manual flow: [docs/status.md](docs/status.md#quick-start-the-manual-way).

</details>

---

## What is measured

| Test | Result | Context |
|---|---|---|
| SWARog test suite on Celeron M (900 MHz, no SSE3) | **84 of 84** | 28 32-bit programs built with LLVM 18, 19 and 23; byte-identical to Haswell under Intel SDE ([real-hardware.md](plugins/swarog/docs/real-hardware.md)) |
| BitNet on Eee PC (Celeron M, 1 GB RAM) | **runs**, ~7.5 s per token | 1,794 replaced sites, no source edit; two 64-token runs byte-identical to Core i5. Falcon-E 1B ~7.5 s/tok (~5.2 s/tok faster mode), BitNet 2B ~35 s/tok. Built by hand ([post](site/blog/posts/2026-12-23-llm-computer-at-home/en.md)) |
| BitNet on Ivy Bridge (i5-3450, clean runs 2026-12-19) | **???? → words**, 11.3 tok/s (tg32) | With `fma-unfused` opt-in (vs 2.0 tok/s exact FMA, 13.0 tok/s hand-written SSSE3; stock output was 64 `?` bytes). Built by hand ([report](archive/2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md)) |
| llama.cpp `b13418` on Core i5-3450 (TriLM 1.5 B) | pp64 **21.9** vs **9.1**; tg32 **13.3** vs **6.5** tok/s | Built by KOVAL in a microVM; byte-identical output. **Came mostly from a newer compiler** (GCC 14.2 vs 11.4), not CPU-specific instructions ([report](archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md)) |
| x86 coverage (measured 2026-12-24/26) | **87–88%** build, **77–80%** sure | Rust (6,317), C (6,775), C++ (6,775). Rust on Core 2: 5,499/6,291 functions (87%), 895/1,019 instructions (87%), 1,301/2,046 (63%) of Intel XED 2026.11.29 ([support-matrix.md](plugins/swarog/docs/support-matrix.md)) |

---

## What builds and what does not

Suite of 20 popular projects built unchanged on 2026-12-25 for Ivy Bridge:

- **13 build as they are:** llama.cpp, xxHash, zstd (with `swarog-as` test image), whisper.cpp, lz4, brotli, SQLite, libjpeg-turbo, OpenBLAS (static library only, needs an option for another CPU), hexyl, ripgrep, fd, bat (last three with a warning).
- **3 need options** (suggested by KOVAL in this branch): BLIS, ncnn, x265.
- **4 do not build yet:** curl (missing OpenSSL dev packages), dav1d (Meson), FFTW (git lacks generated files), BitNet (install step asks for a missing file; works when built by hand with SWARog).

Full table, limits, workspace map and related projects: [docs/status.md](docs/status.md).

---

## Where it stands

The core loop works end to end, and this branch adds `swarog-as`, FP16 and AMX in SWARog, `[[fetch]]`, recipes, suggested options, the event log, `KOVAL_ROLE_MAP` and install codes. KOVAL Guard, the computer second factor, dangerous-act approvals, server plugin loading, access-request forms, and inline assembly are **in progress**. No release yet and no public server. See [docs/status.md](docs/status.md#status) and [docs/roadmap.md](docs/roadmap.md).

## Documents

- Status, architecture diagram, workspace, `koval.toml` sample, 20-project table: [docs/status.md](docs/status.md)
- Installing and Firecracker: [docs/install.md](docs/install.md), [docs/deployment-firecracker.md](docs/deployment-firecracker.md)
- Probe, hardware profile, `koval.toml` (recipes, `[[fetch]]`): [docs/probe.md](docs/probe.md), [docs/hardware-profile.md](docs/hardware-profile.md), [docs/koval-toml.md](docs/koval-toml.md)
- CLI, HTTP API, panel: [docs/cli.md](docs/cli.md), [docs/api.md](docs/api.md), [docs/panel.md](docs/panel.md)
- SWARog, assembly, `swarog doctor`, GitHub Action: [plugins/swarog/README.md](plugins/swarog/README.md), [plugins/swarog/docs/assembly.md](plugins/swarog/docs/assembly.md), [docs/swarog-doctor.md](docs/swarog-doctor.md), [action/doctor/README.md](action/doctor/README.md)
- Auth, roles, event log, provenance: [docs/auth-keycloak.md](docs/auth-keycloak.md), [docs/roles.md](docs/roles.md), [docs/log.md](docs/log.md), [docs/provenance.md](docs/provenance.md)
- In progress: [docs/guard.md](docs/guard.md), [docs/second-factor.md](docs/second-factor.md), [docs/frontends.md](docs/frontends.md)
- Roadmap, development, translations: [docs/roadmap.md](docs/roadmap.md), [docs/development.md](docs/development.md), [docs/translations.md](docs/translations.md)

## Contributing and licence

See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md). *Kowal* is Polish for blacksmith: a binary shaped for the machine that runs it, not the one that compiled it.

MIT licence, see [LICENSE](LICENSE).
