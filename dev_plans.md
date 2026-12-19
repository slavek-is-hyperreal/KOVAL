# Koval development plan: language-independent builds

**Date:** 2026-12-03
**Status (reviewed 2026-12-18):** historical plan of 2026-12-03; the current plan is `docs/roadmap.md`, which wins where they differ. Progress since: Priority 0 is done (items marked below), Stage 1 and the C/C++ part of Stage 2 are done (`BuildBackend` trait in `server/src/backend/`, Rust and C backends), Stage 5 is done (`docs/hardware-profile.md`). Stage 3 (Go, Zig), Stage 4 (OxiScript), Stage 5b and Stage 6 are not done.

## Goal

Today Koval forges Rust binaries: the probe and the hardware profile are language-neutral, the build step is `cargo build` with `RUSTFLAGS`. The goal is to make the build step pluggable, so the same profile drives C/C++, Go, Zig and OxiScript builds too, without weakening security.

## What is already language-neutral

- `probe/`: CPU flags, cache topology, measured memory bandwidth, storage stack, GPU (Vulkan), NUMA, frequencies, kernel.
- `schema/`: the hardware profile.
- `server/`: queue, workers, SQLite state, tokens, rate limiting, webhooks, build cache, UI.

Rust-specific: `server/src/worker.rs` (`prepare_cargo_envs`, `run_cargo_build`, `RUSTFLAGS`, cargo target triples), `server/src/pgo.rs` (`llvm-profdata` flow), `koval.toml` rules (`features`, `rustflags`), `server/src/targets.rs` (Rust triples and linkers).

## Priority 0: fix before adding languages

1. **Done (see `docs/security-review-2026-12.md`, A-1).** **Admin privileges are a fixed public string.** `server/src/routes/tokens.rs` (lines 39, 89, 125) grants admin rights only when the bearer token equals the literal `"koval_tkn_default_admin"`, which README, `docs/api.md`, `docs/cli.md`, `docs/development.md` and `test_install.sh` publish. The random bootstrap token from `bootstrap_admin_token` (`server/src/main.rs`) is therefore never an admin, and any server started with `KOVAL_ADMIN_TOKEN=koval_tkn_default_admin` (as the docs suggest) has a publicly known admin password. Fix: store an `is_admin` flag with the token row, set it for the bootstrap token, check the flag (never a string), remove the literal from docs and scripts, print the generated token once and never to a log that is kept.
2. **Done (Firecracker microVM per job; `docs/deployment-firecracker.md`).** **Every job runs in the server's own container.** `worker.rs` runs `git`, `cargo` and `tar` directly. A build executes code from the repository being built (`build.rs`, proc macros; with C: Makefiles, CMake scripts, configure). One malicious repository can read other jobs' sources, artifacts, the SQLite database and the tokens. Fix before any new language: one sandbox per job (rootless container or gVisor/microVM), read-only toolchain, no network after the dependency fetch step, CPU/memory/time/disk limits, artifacts copied out by the server, the database never mounted into the sandbox.
3. **Done (`LICENSE` exists).** **No `LICENSE` file.** README says MIT but the repository has no licence file, so GitHub (and anyone else) sees it as unlicensed. Add `LICENSE` (MIT) with the copyright line.
4. **Open (see `docs/crypto-inventory.md`; the plan there uses SHA-384 and a post-quantum attestation instead of SHA-256 sums).** **Prebuilt probe binaries in git.** `server/src/assets/probe_*` are committed executables nobody can audit. Build them in CI from `probe/`, publish them with SHA-256 sums, and have `install.sh` verify the sum.

## Stage 1: a build-backend interface (done)

- A `Backend` trait in the server: `detect(repo) -> bool`, `plan(profile, koval_toml, target) -> BuildPlan` (command, args, env, output paths), `run(plan, sandbox) -> Artifact`, optional `pgo_*` hooks.
- Move the cargo code behind it with no behaviour change; the existing tests must pass unchanged.
- `koval.toml` gets `[build] backend = "cargo" | "cc" | "cmake" | "go" | "zig" | "oxi"` (default: detected), and rule outputs become backend-neutral: `features`, `defines`, `flags` (backend-specific list), `env`.
- The cache key includes the backend name and its toolchain version.

## Stage 2: C and C++ (`cc`, `make`, `cmake`) (done for x86_64 CMake, autotools and make; cross targets and meson not yet)

- Map the profile to `-march`/`-mtune` (or explicit `-m<feature>` lists for a build box with a different CPU), cache sizes and line size as `-D KOVAL_L1D_BYTES=...`, NUMA/io_uring as defines.
- Cross targets through the existing triples (`aarch64`, `armv7`, `i686`, `armv6`) with clang or gcc cross toolchains in the image.
- PGO: `-fprofile-generate`/`-fprofile-use` (gcc) and `-fprofile-instr-generate` (clang), reusing the two-phase flow.
- Test projects: a SIMD-heavy C program and a CMake project, with goldens of the generated flags.

## Stage 3: Go and Zig

- Go: `GOAMD64=v1..v4`, `GOARM64`, `GOARM`, from the CPU flags; PGO through `default.pgo`.
- Zig: `-Dcpu=<model>+feature-list`, cross targets built in.

## Stage 4: OxiScript (`oxi`)

OxiScript (https://github.com/slavek-is-hyperreal/oxiterm) compiles to Wasm and, for native code, through w2c2 to C and a C compiler. A Koval `oxi` backend is therefore mostly the C backend plus an `oxi build` step. Its native path is still changing, so start this stage only once it has settled. Keep the projects independent: Koval gets an `oxi` backend, OxiScript does not depend on Koval.

## Stage 5: a documented hardware-profile format (done: `docs/hardware-profile.md`)

Publish the profile schema (`schema/`) as a versioned, documented JSON format, so other tools can read it. One planned reader is OxiScript's measured CPU/GPU placement (`@place(auto)`), which needs exactly this data (cache sizes, memory bandwidth, Vulkan limits, VRAM).

## Stage 5b: GPU measurements in the hardware profile (proposal 2026-12-03)

A consumer (OxiScript's automatic CPU/GPU placement) needs measured GPU figures, not only the device name and VRAM. Proposed as an **additive** change of format version 0 (new optional members, so old producers and consumers keep working; see `docs/hardware-profile.md` clause 9.1), measured by `koval-probe` per Vulkan device under a hard time limit (a few seconds):

| member (in a Device object) | type | unit | meaning |
|---|---|---|---|
| `upload_mibs` | float or null | MiB/s | host-to-device copy of a 64 MiB buffer, median of several runs |
| `readback_mibs` | float or null | MiB/s | device-to-host copy of the same, including the map |
| `launch_us` | float or null | microseconds | an empty compute dispatch plus wait, median |
| `compute_gops` | float or null | 10^9 simple ops/s | a fixed integer kernel (e.g. 3x3 box blur) over a resident 4096x4096 RGBA8 image |
| `driver_version` | string or null | none | Vulkan `driverInfo`, so a driver update invalidates cached measurements |

Plus a CPU member `simd_mibs` (a fixed SIMD-friendly kernel, all cores). Measured on 2026-12-03 on an AMD R7 260X: upload about 3 GB/s, readback about 1 GB/s (under investigation, possibly the consumer's own readback path), kernel 10 ms for the 4096x4096 blur. Spec text, JSON Schema and `schema/src/lib.rs` change together when this is adopted.

## Stage 6: measure the claim

README says a tuned binary can be up to 10x faster. Back it with a benchmark: the same programs built generic (x86-64 baseline and x86-64-v3) and with Koval, on at least three machines (an old 32-bit x86, an ARM board, a modern x86 with AVX2). Report medians with confidence intervals, and list the cases where Koval does not help. Generic-level builds plus runtime dispatch capture much of the gain; the benchmark should show where per-machine builds add more.

## Brief for the agent session

- Do Priority 0 first, one pull request each, with tests (an admin-flag test, a sandbox escape test that tries to read the database and another job's directory, a licence check).
- Then Stage 1 as a pure refactor (no behaviour change, all existing tests green), then Stage 2.
- Every stage ends with an adversarial review: a separate agent tries to break the new code (malicious repositories, hostile `koval.toml`, path traversal in artifact paths, oversized outputs, timeouts, cache poisoning through a crafted profile).
- Never run untrusted repositories outside the sandbox, not even to test the sandbox.
- Licences: permissive only for anything added to the repository.

## Open questions for the owner (1 and 4 are answered: Firecracker microVMs and multi-user, see `docs/roadmap.md`)

1. Sandbox technology: rootless Podman per job, gVisor, or Firecracker microVMs?
2. Should C/C++ builds allow network access during the build (many CMake projects fetch dependencies), or only in a separate, cached fetch step?
3. Which toolchains ship in the image (gcc, clang, both; which cross compilers)? Image size grows quickly.
4. Is the target multi-user (several people's tokens on one server) or personal? The sandbox requirements differ.
