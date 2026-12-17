# Koval Roadmap

This is a living document. Priorities shift as the project grows and as people
actually use it and report what matters. MIT license — everything here is open
for contribution.

---

## What exists today

The core loop works end-to-end:

- **probe** — collects CPU flags, cache topology, memory bandwidth and memory latency pointer-chasing (L1, L2, L3, RAM),
  storage stack (io_uring, O_DIRECT, SSD throughput), GPU via Vulkan/ash,
  NUMA topology, CPU base/max frequencies, and kernel version
- **server** — HTTP API, bounded job queue, async worker, SQLite state,
  bcrypt token auth, sliding-window rate limiting
- **webhooks** — HMAC-signed POST delivery on job completion or failure
- **token management** — create/list/revoke via API and CLI
- **job history** — GET /jobs, browser UI at GET /ui
- **koval CLI** — config, token, job, webhook, and pgo subcommands
- **cross-compilation** — support for compiling to `aarch64-unknown-linux-gnu`, `armv7-unknown-linux-gnueabihf`, `x86_64-unknown-linux-musl`, `i686-unknown-linux-musl`, and `arm-unknown-linux-gnueabihf` target architectures
- **workspace support** — multi-binary and workspace auto-detection
- **build cache** — cache hits based on hardware profile and project/git reference
- **koval.toml self-build** — Koval is configured to compile itself with optimized hardware-aware rules
- **production deployment** — ready-to-use Dockerfile, target architecture options, and docker-compose configurations
- **PGO support** — Profile-Guided Optimization (PGO) two-phase compilation pipeline, raw profile uploading (`.profraw`), automated profile merging (`llvm-profdata`), and CLI subcommands `pgo instrument` and `pgo upload`
- **smart installer** — Zero-setup hardware-aware binary installer via `/install/:project` and `/forge/install`

What it cannot do yet is listed below.

---

## Next — things that should exist before calling this v1

### Default hardware rules for projects without `koval.toml`

Today a project without `koval.toml` gets a generic build. The server
should map the profile to safe defaults: `-C target-cpu=<model>`, or an
explicit `target-feature` list when the build host and the target differ.
These defaults are flags that never change numeric results; see the
OxiScript rule.

### Cache-aware builds

The probe measures cache sizes and latencies. Planned steps:

- structured cache fields in the KHP format;
- `koval.toml` rules on cache sizes;
- compile-time constants for programs (`build.rs` / `-DKOVAL_L1D_BYTES`);
- GCC `--param l1-cache-size/l2-cache-size` in the C plugin;
- BOLT for code layout.

### SIMD laddering (SWARog)

Per-operation fallback from AVX-512/AVX2 to the best rung the target
supports, instead of scalar code; see `ideas/swarog.md`.

### GitHub Actions integration

A `koval-action` that runs the probe in CI, submits the build to
a self-hosted Koval server, and downloads the result. The probe
would collect the runner's hardware profile, which is deterministic
per runner type — so cached builds would hit reliably.

### Incremental builds

Clone the repo, check if `target/` from a previous build is available
for this `git_ref`, use `--incremental`. Requires artifact storage to
keep the `target/` directory between builds, not just the final binary.
High complexity, high payoff for large projects.

---

## Long term — things that would make this something else entirely

### C and C++ support

Clang compiles to LLVM IR. The koval.toml rule engine is language-agnostic
already — it maps hardware properties to compiler flags. Supporting C/C++
means adding clang invocation alongside cargo in `worker.rs` and extending
`koval.toml` to specify which build system to use.

The Linux kernel compiles with clang. A Koval-built kernel optimized for
the exact machine it runs on is not a ridiculous idea.

### BOLT binary optimization

Facebook's BOLT post-link optimizer rewrites binary layout based on
execution profiles. Same two-pass structure as PGO, applied after
linking. For latency-sensitive binaries, BOLT improvements can be
substantial on top of PGO.

### GPU-accelerated LLVM passes

This is speculative. The detailed hypothesis and research protocol for this concept are parked in [ideas/gpu_compilation_research.md](../ideas/gpu_compilation_research.md).

### Hardware-bound licensing

Vendor-side license key validation tied to the target machine hardware
fingerprint. A license key issued at purchase is bound to the probe's
hardware profile on first activation. Subsequent builds verify the key
matches the original fingerprint. Enables Koval as a distribution and
activation layer for commercial software.

---

## What this will never try to be

A general-purpose CI system. There are excellent options for that.
Koval does one thing: it knows the hardware and forges binaries for it.

---

## Contributing

All of the above is open. If something on this list matters to you,
open an issue before starting — not to ask permission, but to avoid
duplicating work and to get early feedback on the approach.

The things most likely to be useful to more people, roughly in order:
GitHub Actions integration, incremental builds, C/C++ support.

The things most likely to be interesting to work on, in no particular
order: BOLT, GPU-accelerated LLVM passes, hardware-bound licensing.