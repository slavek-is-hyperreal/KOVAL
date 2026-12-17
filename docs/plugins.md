# Build plugins (design, draft)

Status: design draft for the `dev` branch. Nothing here is implemented yet
unless marked **(done)**.

Koval is a layer: user → API → Koval core (queue, probe/KHP, sandbox, cache,
artifacts, PGO orchestration, provenance) → **language plugin**. The pattern
follows Cloud Native Buildpacks (`detect` / `build`), with the hardware
profile (KHP) as an explicit input.

## Why not "everything through LLVM IR"

LLVM IR alone is not enough. Several CPU-dependent choices are made in the
language frontend, before IR exists: `#[cfg(target_feature)]`,
`#ifdef __AVX2__`, and runtime dispatch in libraries. Bitcode from different
LLVM versions (rustc, zig, system clang) is not compatible. Standard
libraries ship precompiled for a generic CPU. Build systems drive
compilation and linking themselves. And some toolchains do not use LLVM at
all (Go, JVM, .NET, GHC native).

So Koval uses two layers:

1. **Thin per-language adapter (plugin).** It detects the project, passes CPU
   flags to the frontend and, where possible, emits LTO bitcode
   (`-Clinker-plugin-lto` for Rust, `-flto` for clang/zig).
2. **Shared LLVM link layer (`llvm-link` plugin, later).** It runs full LTO,
   PGO and BOLT against the hardware profile once for every LLVM language,
   including mixed programs (Rust + C). The LLVM version of `lld` and the
   linker plugin must match the frontend's.

## Phases and the sandbox

Every job runs in this order. Only phase 2 runs untrusted code.

| Phase | Where | Network | Writes |
|---|---|---|---|
| 0. source | core | allow-listed git hosts only | `/work/src` (clone at resolved commit SHA) |
| 1. fetch | sandbox, plugin `fetch` | allow-listed registries only | `/work/deps` |
| 2. build | sandbox, plugin `build` | **none** | `/work` (rw), `/out` (rw); rest read-only |
| 3. collect | core | none | artifact store |

The collect phase is the only exit. Core copies only the files the plugin
declares in `/out`. It refuses symlinks, enforces a size limit, records a
SHA-256 for each file and discards everything else when the sandbox is
destroyed.

Sandbox levels, in order of preference:

1. MicroVM per job (Firecracker or Cloud Hypervisor). Needs KVM.
2. gVisor (`runsc`) as the container runtime.
3. Minimum: a rootless Docker container per job with `--network none`,
   `--read-only`, `--cap-drop ALL`, `--security-opt no-new-privileges`, a
   non-root uid, cgroup limits (CPU, memory, pids), a sized tmpfs and a
   wall-clock timeout. It has no access to the database, secrets or other
   jobs' artifacts.

## Plugin package

A plugin is a pinned container image (OCI) or microVM image with its own
toolchain. Its entry point is `koval-plugin`. The image digest is pinned in
server configuration and its signature is verified before use.

### Manifest (`koval-plugin.toml`, inside the image)

```toml
id = "rust"                    # unique id
version = "0.1.0"
khp_versions = ["0"]           # KHP schema major versions understood
detect_files = ["Cargo.toml"]
capabilities = ["pgo", "cross", "lto-bitcode"]
targets = ["x86_64-unknown-linux-gnu", "i686-unknown-linux-musl"]
[resources]
min_memory_mb = 2048
default_timeout_secs = 3600
```

### Protocol

`koval-plugin <command>` reads one JSON object on stdin and writes one JSON
object on stdout. Logs go to stderr. A non-zero exit code means failure.

`detect` input: `{ "src": "/work/src" }`

`detect` output:
`{ "detected": true, "confidence": 100, "project": { ... plugin-specific ... } }`

`fetch` input: `{ "src": "/work/src", "deps": "/work/deps", "project": {...} }`

`fetch` output:
`{ "lockfile_sha256": "…", "sources": ["https://index.crates.io/…"] }`

`build` input:

```json
{
  "src": "/work/src",
  "deps": "/work/deps",
  "out": "/out",
  "project": { },
  "khp": { },
  "flags": { "rustflags": "-C target-cpu=…", "cflags": "…", "env": { } },
  "target": "x86_64-unknown-linux-gnu",
  "mode": { "kind": "normal" },
  "selection": { "binary": null, "package": null }
}
```

`mode.kind` is one of:

- `normal`
- `pgo_instrument`, with `profile_dir`
- `pgo_optimize`, with `profdata` (a path inside the sandbox)

`build` output:

```json
{
  "artifacts": [ { "path": "/out/foo", "kind": "executable" } ],
  "flags_used": { },
  "tool_versions": { "rustc": "rustc 1.9x.0 (…)", "cargo": "…" }
}
```

`flags` are computed by the **core** from KHP plus the `koval.toml` rules
(`forge.rs`). The plugin may only map them onto its toolchain; it must not
invent extra CPU flags. This keeps the rule engine in one place and lets
tests check that a profile without AVX2 never yields AVX2 code.

## In-process backend trait (step 1)

**Status: done.** `server/src/backend/mod.rs` defines the trait and
`server/src/backend/rust.rs` holds `RustBackend`. The signatures differ from
the sketch below (explicit `binary`/`package` in `detect`, `tool_versions`,
and a `BuildError` enum), see the code.

Before any container work, `worker.rs` is split behind a trait. The
existing cargo logic moves into `RustBackend` **without behaviour change**,
and all existing tests must stay green.

```rust
pub trait BuildBackend: Send + Sync {
    fn id(&self) -> &'static str;
    fn detect(&self, src: &Path) -> Option<Detection>;
    fn build(&self, req: &BuildRequest) -> Result<BuildOutput, BuildError>;
}
```

The core keeps clone/checkout, config evaluation, PGO bookkeeping,
packaging, hashing, cache, artifacts and webhooks. Later an
`ExternalPluginBackend` implements the same trait by running
`koval-plugin` inside the sandbox.

## Cache key

The cache key is the SHA-256 of canonical JSON with these fields:

- plugin id, plugin version, image digest
- `tool_versions`, as reported by the plugin
- KHP hash
- hash of the effective rules (the `koval.toml` content)
- resolved commit SHA (never a mutable branch name)
- target
- build mode, plus the PGO profile hash when the mode is `pgo_optimize`
- binary/package selection

## Compatibility tests (shared by all plugins)

- A profile without AVX2 produces a binary with no AVX2 instructions
  (checked by disassembly, and by running it on an i686 machine).
- PGO round trip: instrument, run, merge, optimize. The optimize build
  succeeds and uses the profile.
- The cache key is deterministic for identical inputs and changes when any
  single input changes.
- The build phase has no network access.
- Symlinks and undeclared files in `/out` are rejected.

## Toolchains inside the microVM (planned)

The guest root filesystem (Debian stable) provides only the base system and
C/C++ tools. Language toolchains come on a separate **read-only toolchain
drive** for each plugin version:

- **Rust:** a pinned rustup toolchain with its targets (musl, i686, armv6,
  ...) and `llvm-tools`, checked against the hashes in rustup's signed
  channel manifest. `llvm-profdata` from `llvm-tools` matches rustc's LLVM,
  which PGO requires.
- The drive's digest is part of the cache key. `tool_versions` runs inside
  the VM, against that drive.
- **Fetch phase:** a separate VM with egress limited to allow-listed
  registries. It runs `cargo fetch` / `cargo vendor` and writes the vendored
  dependencies to the input disk. It reads the repository's
  `.cargo/config.toml` and `rust-toolchain.toml`, so it must never run on
  the host.
- **Build phase:** `cargo build --offline --locked`, with no network.
