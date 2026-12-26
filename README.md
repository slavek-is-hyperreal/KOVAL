# Koval

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/logo-dark.svg">
  <img alt="KOVAL: a hammer strikes an anvil and sparks fly" src="docs/img/logo-light.svg" width="360">
</picture>

> *Kowal* (Polish): a blacksmith. One who takes raw metal and forges it into something precise, purpose-built, and exactly right for the hand that will use it.

**Koval is a hardware-aware build server.** A small probe (the `probe` crate; the install script names the binary `koval-probe`) measures the target machine (CPU features, cache topology, memory bandwidth, storage stack, GPU). The server turns that hardware profile into per-machine compiler flags, builds the project on a separate build host, and returns a binary made for that exact machine instead of a generic baseline.

Status: early development, no release yet. The core loop works end to end; several designed parts are only partly done or not started. See the [status table](#status) and [what builds today](#what-builds-today).

---

## The problem

Rust gives you `target-cpu=native`, but only if you compile *on* the target machine. The moment you want a dedicated build box you lose that, and you are back to lowest-common-denominator binaries. For SIMD-heavy numerical code, tensor engines, or anything that dispatches differently on SSE2, AVX and AVX2 or sizes buffers to the cache, a generic binary can leave a lot of performance on the table.

Koval separates **hardware knowledge** (collected on the target) from **compilation** (done on a build host), and runs the compilation, which executes untrusted build scripts, in a sandbox.

---

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/how-it-works-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/img/how-it-works-light.svg">
  <img alt="How Koval works: koval-probe on the target machine sends a hardware profile (KHP JSON) to POST /build on the build host; koval.toml rules and defaults become compiler flags; fetch vendors dependencies in bwrap with an allow-listed network; the build runs in a Firecracker microVM with no network, and only declared outputs leave; a strict extractor collects them; the artifact and its SHA-256 go back to the koval CLI / HTTP. An exact repeat is served from the cache." src="docs/img/how-it-works-light.svg" width="960">
</picture>

1. **Probe.** The probe runs on the target and prints a JSON hardware profile. The format is specified in [docs/hardware-profile.md](docs/hardware-profile.md).
2. **Submit.** The profile, a project Git URL, a ref, and optionally a binary name, a target triple and CMake arguments go to `POST /build`.
3. **Flags.** The server maps the profile to compiler flags with the project's `koval.toml` rules. A project without `koval.toml` gets safe default rules derived from the profile's CPU features (flags that never change numeric results). See [docs/koval-toml.md](docs/koval-toml.md).
4. **Cache key.** The key is a SHA-256 over canonical JSON of everything that affects the result: build backend, toolchain versions, resolved commit, effective flags/features/environment, normalised profile, target and selection. An exact repeat by the same user is served from that user's own cache.
5. **Sandbox.** Dependencies are vendored in a separate fetch step. The build then runs in its own Firecracker microVM, started through the Firecracker jailer, with no network interface. Only declared outputs leave the VM, through a strict extractor.
6. **Download.** Status, log and the packaged binary come back over the API or the CLI.

### Build backends

| Backend | Detected by | Notes |
|---|---|---|
| Rust (cargo) | `Cargo.toml` | Pinned Rust 1.101.0 toolchain in the guest image. The server accepts the `target` values `aarch64-unknown-linux-gnu`, `armv7-unknown-linux-gnueabihf`, `arm-unknown-linux-gnueabihf` (ARMv6), `x86_64-unknown-linux-musl`, `i686-unknown-linux-musl` and `wasm32-unknown-unknown`; without `target` the build is for the build host's architecture. Dependencies (crates.io only, `Cargo.lock` required) are vendored before the build and built `--offline --locked`. PGO supported. |
| C / C++ | `CMakeLists.txt`, `configure`, `Makefile` | gcc 14 / clang 19 / cmake 3.31 in the Debian guest image, x86_64 and 32-bit x86 (`i686-unknown-linux-gnu`, against Debian 12's libraries), no network while building (what a build would download is named in `[[fetch]]` and fetched before). Flags come from the default hardware rules (`-m...` per CPU feature), followed by the project's `koval.toml` rules; `-ffp-contract=off` is added when FMA-capable flags are used, so results do not depend on the machine. `meson.build` is recognised but not supported. |

Details: [docs/plugins.md](docs/plugins.md).

### Sandbox and guest images

Each job runs in a KVM microVM (2 vCPUs by default) started through Firecracker's jailer: own chroot, PID and network namespaces, its own uid, cgroup v2 limits, wall-clock timeout. Root is limited to one small helper (`core/sandbox/koval-jail`) that the dedicated `koval` service user may call through sudo.

The guest images are our own: a **Debian 13 (trixie)** root filesystem built with `mmdebstrap` from the signed Debian archive, and a **Linux 6.18** guest kernel built from kernel.org sources with a verified signature and Firecracker's minimal microVM configuration (no modules, no network drivers). The Rust image adds a pinned toolchain whose release manifest signature is verified. The server fails closed: if the sandbox is not configured, jobs fail; there is no fallback to building on the host. See [docs/deployment-firecracker.md](docs/deployment-firecracker.md).

### Users and roles (multi-user)

- **Identity provider (OIDC).** The server is an OIDC resource server and lets nobody in any other way. Users, sign-up, login and roles come from the provider (the installer sets up Keycloak); the roles are `koval-read`, `koval-build` and `koval-admin`. Tokens are verified against the realm's JWKS. Only **ES384 (P-384)** signatures are accepted; 256-bit curves, `none` and `HS*` are refused. The repository ships a Keycloak deployment (`deploy/keycloak/`: pinned compose file, realm template, signing-key rotation: checked hourly, a new P-384 key every 6 hours).
- **No API tokens.** When the provider is broken, a local break-glass command on the server host creates a short-lived admin token. A provider of your own works if it signs access tokens with ES384; its users get roles only if the token carries them as Keycloak does (see the details).
- **Per-user data.** Each OIDC subject maps to its own principal, so jobs, webhooks and rate limits are per user; other users' jobs return 404.
- **Agents and CI** use service accounts of the provider (client credentials), with no prompts.

Details: [docs/auth-keycloak.md](docs/auth-keycloak.md).

### CLI: human and agent modes

The `koval` CLI has two renderers over the same typed data (`koval-client`):

- **Human mode** is the default on a terminal: tables and short messages.
- **Agent mode** (`--json` or `KOVAL_OUTPUT=json`, also automatic without a TTY for colour and progress): one JSON document per command, NDJSON for `job wait`; every object has `"schema": 1` and a `"type"`; errors are JSON with a stable code such as `KV-A0002`; the CLI never prompts.
- **Stable exit codes** (0 ok, 1 build failed, 2 usage, 5 policy, 6 auth, 7 not found, 10 infrastructure, 11 rate limited, 12 timeout, ...).
- **Discoverability:** `koval schema` describes commands, exit codes, errors and output types; `koval explain KV-A0002` explains one error code.
- **Login:** `koval login` (Keycloak device flow with PKCE, works over SSH) and `koval logout`; service accounts via `KOVAL_OIDC_CLIENT_ID` and `KOVAL_OIDC_CLIENT_SECRET_FILE`.

Full reference: [docs/cli.md](docs/cli.md).

### Provenance and trust levels

A server with signing keys signs an in-toto / SLSA statement for every finished build with two **post-quantum** signatures (ML-DSA-87 and SLH-DSA-SHA2-256s, both required), records it in its own append-only transparency log and serves it with the public keys; `koval verify` checks the signatures, the SHA-384/512 digests of the artifact and the log inclusion proof. Keys are created by an explicit admin command; without them builds finish unsigned. **Not done:** input trust levels in the statement, signed guest images, consistency proofs, a cryptographic bill of materials. See [docs/provenance.md](docs/provenance.md) and [docs/crypto-inventory.md](docs/crypto-inventory.md).

---

## Result: llama.cpp on an Ivy Bridge desktop

llama.cpp `b13418` built by Koval through the API, in a jailed microVM, for an Intel Core i5-3450 (SSE4.2/AVX/F16C, no AVX2 or FMA), compared with the official release binary's `ivybridge` variant on a ternary 1.5 B model (`llama-bench -t 4`):

| | prompt (pp64) | generation (tg32) |
|---|---|---|
| official release | about 9.1 tok/s | about 6.5 tok/s |
| built by Koval | about 21.9 tok/s | about 13.3 tok/s |

Output was byte-identical on four prompts at temperature 0. **Why:** the TQ2_0 dot product has hand-written kernels only for AVX2 and NEON, so both builds run the same portable code. The gain comes **mostly from building locally with a newer compiler** (GCC 14.2 versus 11.4 vectorised the generic loop better); it does **not** come from CPU-specific instruction selection, because the official variant uses the same ISA level. See the [report of 2026-12-17](archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md).

---

## SWARog

Koval's neighbour project in this repository, in [plugins/swarog/](plugins/swarog/README.md): a deterministic LLVM pass that lowers x86 SIMD intrinsics (AVX2, SSE4, BMI, AES-NI, ...) to code a weaker CPU can execute, one operation at a time, with no rewriting of source code. It exists so that code written for AVX2 can run on, say, an Ivy Bridge without falling back to scalar code. It is part of Koval's build pipeline for C/C++ and Rust on x86: the server scans the returned binaries against the target CPU and, depending on the `[swarog]` table, rebuilds with SWARog, fails the job or only warns. See [docs/koval-toml.md](docs/koval-toml.md) and [plugins/swarog/docs/koval-integration.md](plugins/swarog/docs/koval-integration.md).

---

## Project integration

A Rust or C/C++ project may add one file, `koval.toml`, declaring which hardware conditions enable which compiler flags and features. No server change is needed per project.

```toml
# koval.toml
[[rules]]
cpu_flags = ["avx2"]
features  = ["avx2"]
rustflags = ["-C", "target-feature=+avx2"]

[[rules]]
require_io_uring = true
features = ["io_uring"]

[[rules]]
min_gpu_vram_gb = 4.0
features = ["vulkan"]
```

Reference: [docs/koval-toml.md](docs/koval-toml.md).

---

## Quick start

On a Linux x86_64 host with KVM, as yourself:

```bash
deploy/setup.sh --check    # only looks
deploy/setup.sh            # from a fresh checkout to a running server and your own account
```

The wizard shows its plan before it changes anything. Guest images are not published: how to build them,
unattended use and the manual way are in [docs/install.md](docs/install.md).

<details>
<summary>The manual way</summary>

The full procedure, including the guest images, is in [docs/deployment-firecracker.md](docs/deployment-firecracker.md). In short:

```bash
# 1. Build the server, CLI and probe
cargo build --release

# 2. One-time host setup (root): installs pinned Firecracker + jailer and the koval-jail helper
sudo core/sandbox/setup-host.sh /path/to/firecracker-release-dir

# 3. Install and start the service (loopback only, user `koval`).
#    The guest kernel and root filesystems must already be in
#    /usr/local/lib/koval/images (or KOVAL_IMAGES_DIR), and their names in
#    /etc/koval/server.env must be right; see the deployment guide.
sudo KOVAL_FETCH_SYSROOT=/path/to/pinned/rust/toolchain \
     deploy/systemd/install-service.sh target/release/server
```

Then, from any machine that can reach the server:

```bash
koval config set-server http://127.0.0.1:8090    # default of the systemd service
koval login                                      # in a browser, at the server's identity provider

# On the target machine: build for this machine, follow the log, download the result
koval build https://github.com/you/my-project --output out

# For another machine: measure it there, then build from anywhere
koval probe --save machine.json
koval build https://github.com/you/my-project --profile machine.json --output out
```

`koval job download <job-id> --extract` fetches the result of an earlier build; see [docs/cli.md](docs/cli.md). The same request can be sent without the CLI ([docs/api.md](docs/api.md)).

</details>

**Development without the sandbox.** `KOVAL_SANDBOX=host-unsafe-dev cargo run -p server` builds on the host (Rust only, never for untrusted code). The server listens on port 8080 (all interfaces unless `KOVAL_BIND` is set) when run directly, on 127.0.0.1:8090 under the systemd unit and on 127.0.0.1:8731 in `docker-compose.yml`. The Docker image and compose file are meant for development and tests: they do not configure the Firecracker sandbox, so without `KOVAL_SANDBOX=host-unsafe-dev` jobs fail with "sandbox not configured". See [docs/development.md](docs/development.md).

---

## Status

**Works**: implemented and tested. **Partial**: usable, with the gap named. **Planned**: not implemented. "Deployed" means: part of the server commit running on the author's build host (27780eb, 2026-12-25). There is no release and no public service.

| Area | State |
|---|---|
| Installation wizard (`deploy/setup.sh`, [docs/install.md](docs/install.md)) | Working on a clean Ubuntu 26.04: `deploy/test-two-machines.sh` runs it in a fresh virtual machine, and a second one with an older CPU then installs a program from that server (passed 2026-12-23). The guest images still have to be built by hand |
| Probe, hardware profile format (KHP v0), JSON Schema | Works |
| One-command installer (`/install/{project}`, `/forge/install`) | Partial: works for projects the server can build; the served probes are prebuilt (CI checks that they belong to the probe source in the tree) and unsigned. Three measuring levels, up to 5 minutes. Deployed |
| HTTP API, bounded queue, SQLite, rate limiting, webhooks (HMAC-signed, SSRF-guarded), build cache | Works, deployed. Every user has an own cache |
| Rust backend: vendored dependencies, cross targets, PGO, workspaces | Works for programs from crates.io dependencies, deployed |
| C/C++ backend (CMake, autotools, make) | Partial: x86_64 and i686; [limits below](#what-builds-today). Deployed for both (i686 since 2026-12-23) |
| Firecracker microVM sandbox with jailer, own Debian trixie and Linux 6.18 images | Works, deployed |
| Default hardware rules for projects without `koval.toml` | Works, deployed |
| Sign-in through an identity provider (OIDC, ES384 only; Keycloak installed by the wizard), roles, break-glass | Works, deployed. Partial: Google login and a production Keycloak setup are up to the operator and not tested here |
| CLI: human and agent modes, `build`, `login`/`logout`, `schema`, `explain`, jobs and `job download`, `verify` | Works |
| Dry run of a build (`POST /plan`, `koval plan`) | Works, deployed |
| Live build log (SSE) and job cancel | Works, deployed. The dependency fetch is not shown |
| SWARog in C/C++ and Rust builds (x86) | Partial: intrinsics only (no inline or external assembly); AVX-512 coverage is partial. Deployed |
| CPUID-guard proofs in the ISA scan | Partial: x86-64 guards only; dispatch tables and some flags cannot be proven. Deployed |
| Link-layer replacements (SWARog Ext, `[swarog_ext] link`) | Partial: C/C++, opt-in, two rules (`ct-memcmp`, `audit-unbounded-copy`). Deployed |
| Cache parameters of the target (`[cache] defines`) | Partial: compile-time constants and GCC `--param`; `koval.toml` rules on cache sizes are planned. Deployed |
| Time-travel test (`[time_travel]`, Y2038 and other clock overflows) | Works, deployed |
| Post-quantum provenance, transparency log, `koval verify` | Partial: needs signing keys; no input trust levels, signed images or consistency proofs. Deployed |
| Panel (`koval-panel`, [OxiUI](https://github.com/slavek-is-hyperreal/oxiterm)) | Partial: log in, list builds, follow and cancel one, webhooks, accounts (administrators); no starting builds ([docs/panel.md](docs/panel.md)) |
| `swarog doctor` | Partial: binaries and their libraries; no core files, source or IR ([docs/swarog-doctor.md](docs/swarog-doctor.md)) |
| GitHub Action [`action/doctor`](action/doctor/README.md) | Partial: in the repository, not released |
| Keycloak deployment files (compose, realm, key rotation, systemd) | Provided |
| Popular projects building unchanged | Partial, deployed: libraries as results, `configure`, `make` and CMake options and submodules in the request. Planned: recipes and a compatibility suite ([roadmap](docs/roadmap.md#popular-projects-build-as-they-are)) |
| Build images from blocks (meson and other tools) | Planned ([roadmap](docs/roadmap.md#build-images-from-blocks)) |
| Out-of-process plugins, [OxiScript](https://github.com/slavek-is-hyperreal/oxiterm) plugin | Planned (contract agreed, see [docs/plugins.md](docs/plugins.md#planned-oxiscript-plugin-agreed-with-the-oxiscript-project-2026-12-17)) |
| Source allow-list, reproducible guest images, BOLT, incremental builds, Zig/Go/kernel plugins | Planned ([docs/roadmap.md](docs/roadmap.md)) |

---

## What builds today

Limits a new user meets first:

- **What is returned.** Cargo binaries; or what a C/C++ project installs: programs, shared and static libraries, headers and pkg-config files (a Makefile without `install`: top-level executables only). Layout in [docs/api.md](docs/api.md). Static libraries with instructions the target lacks are left out of the result, with a warning (no guard can be proven in them).
- **No network while building.** Rust dependencies come from crates.io only and need a `Cargo.lock`. The sources that a C/C++ build would download are named, with a digest, in `[[fetch]]` of `koval.toml` or of a recipe, and fetched before the build ([docs/koval-toml.md](docs/koval-toml.md)); git submodules are fetched only when its `koval.toml` or the request asks for them.
- **C/C++ build systems:** CMake, autotools (`configure --prefix=/usr`) and plain Makefiles; their options come from `koval.toml` or the request (`cmake_args`, `configure_args`, `make_args`). No meson. x86_64 and i686 (Debian 12 and newer; see [docs/koval-toml.md](docs/koval-toml.md#32-bit-x86-i686-unknown-linux-gnu)).
- **Compiler flags in Makefile and autotools projects:** the `CFLAGS` Koval sets replace a `CFLAGS ?= -O3` or `configure`'s default; `-O2` is added when no level is chosen in `koval.toml`. CMake builds are `Release`.
- **Run-time CPU dispatch** can fail the ISA scan (`KV-B0002`) when the scan cannot prove the CPUID guard.
- A build log over 4 MiB is cut in the middle: its beginning and its end are kept.

Trials of 2026-12-21 to 23 for an Ivy Bridge CPU, on a test server with the current code; the failures partly on an earlier commit:

| Result | Projects |
|---|---|
| Built with default options | llama.cpp `b13418`, whisper.cpp 1.9.6, lz4 1.10.0; xxHash 0.8.3 (2026-12-23, with SWARog) |
| Built with options in the request | zstd 1.5.7 (`MOREFLAGS=-DDYNAMIC_BMI2=0`), OpenBLAS 0.3.34 (`TARGET=SANDYBRIDGE`, shared libraries) |
| Failed, ISA scan | zstd 1.5.7 with default options |
| Failed, other | BLIS 2.0 (`configure` needs a name), FFTW from git (generated sources missing), dav1d 1.5.5 (meson), BitNet (submodule, no `koval.toml`) |

---

## Workspace

```
koval/
├── core/         what everybody must trust
│   ├── server/   HTTP API, queue, worker, sandbox, auth, SQLite
│   └── sandbox/  Firecracker jail helper and guest scripts
├── formats/      what both sides speak
│   ├── plugin/       the plugin file: its format and checks
│   ├── schema/       shared types between probe and server, and the profile JSON Schema
│   ├── provenance/   statements, post-quantum signatures, transparency log proofs
│   └── lang/         texts for people in more than one language
├── clients/      speak only through the API
│   ├── client/   koval-client: typed client, token sources, renderers
│   ├── cli/      the koval command-line tool
│   ├── panel/    koval-panel, the App Server of the OxiUI panel
│   └── probe/    runs on the target device, collects the hardware profile
├── plugins/
│   ├── c/        C and C++ guest image and build script
│   ├── rust/     Rust guest image and build script
│   ├── doctor/   swarog doctor
│   └── swarog/   SIMD laddering LLVM pass, its rules and tests
├── cacheparams/  cache-parameters convention (CPC-1, Draft 2) and reference code
├── action/       GitHub Action built on swarog doctor
├── deploy/       installer, systemd, keycloak
├── scripts/      repository checks used by CI
├── site/         the project's static website
├── docs/         documentation
└── ideas/        research notes (not commitments)
```

---

## Related projects

Koval and the [OxiTerm / OxiUI / OxiScript](https://github.com/slavek-is-hyperreal/oxiterm) repository are developed
side by side and use each other:

| Direction | What | Where |
|---|---|---|
| Koval → OxiUI | Koval's main panel is an OxiUI application (an App Server over Koval's JSON API, Keycloak device-flow login). Koval depends on OxiUI here. | [docs/auth-keycloak.md](docs/auth-keycloak.md), [OxiUI App Server guide](https://github.com/slavek-is-hyperreal/oxiterm/blob/main/docs/app-server-guide.md) |
| OxiScript → Koval | Planned: OxiScript builds run through Koval as a build plugin (`oxi build --json`, hardware-aware flags, sandbox, provenance). Koval will call the `oxi` tool as an external program; OxiScript itself never depends on Koval's code, it only reads the published hardware profile format. | [docs/plugins.md](docs/plugins.md#planned-oxiscript-plugin-agreed-with-the-oxiscript-project-2026-12-17) |
| OxiScript → SWARog | OxiScript's native path (w2c2 → C → clang) can use SWARog to run SIMD code on older CPUs. Planned. | [plugins/swarog/README.md](plugins/swarog/README.md) |

## Documentation

- Installing: [docs/install.md](docs/install.md)
- Running the probe on a target device: [docs/probe.md](docs/probe.md)
- Hardware profile format (authoritative spec, JSON Schema): [docs/hardware-profile.md](docs/hardware-profile.md)
- Adding Koval support to a project: [docs/koval-toml.md](docs/koval-toml.md)
- HTTP API: [docs/api.md](docs/api.md)
- CLI: [docs/cli.md](docs/cli.md)
- How Koval works internally: [docs/architecture.md](docs/architecture.md)
- Build backends and plugins: [docs/plugins.md](docs/plugins.md)
- Deploying the Firecracker sandbox and guest images: [docs/deployment-firecracker.md](docs/deployment-firecracker.md)
- Authentication and roles with Keycloak: [docs/auth-keycloak.md](docs/auth-keycloak.md)
- Provenance and signatures: [docs/provenance.md](docs/provenance.md), [docs/crypto-inventory.md](docs/crypto-inventory.md)
- Panel: [docs/panel.md](docs/panel.md)
- Texts in other languages: [docs/translations.md](docs/translations.md)
- `swarog doctor`: [docs/swarog-doctor.md](docs/swarog-doctor.md), GitHub Action [action/doctor](action/doctor/README.md)
- Cache parameters convention: [cacheparams/SPEC.md](cacheparams/SPEC.md)
- CI, branches and versions: [docs/ci.md](docs/ci.md), [docs/branches-and-releases.md](docs/branches-and-releases.md)
- Measured results (dated reports, archived): [llama.cpp](archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md), [bitnet.cpp](archive/2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md)
- Security review: [December 2026, dated report](archive/2026-12-17-security-review-2026-12/security-review-2026-12.md), [SECURITY.md](SECURITY.md)
- Roadmap: [docs/roadmap.md](docs/roadmap.md)
- Development environment: [docs/development.md](docs/development.md), [CONTRIBUTING.md](CONTRIBUTING.md)
- SWARog: [plugins/swarog/README.md](plugins/swarog/README.md)

---

## Name

*Kowal* is the Polish word for blacksmith: someone who does not produce generic parts off a shelf, but shapes metal precisely for its intended use. A binary should be shaped for the machine that will run it, not the machine that compiled it.

## License

MIT
