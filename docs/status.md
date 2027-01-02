# KOVAL Status and Technical Reference (`dev` / next version)

Full reference moved from the previous `README.md` for this branch, the next version. For the short overview, see [README.md](../README.md) / [README.pl.md](../README.pl.md).

---

## The problem

Rust gives you `target-cpu=native`, but only if you compile *on* the target machine. The moment you want a dedicated build box you lose that, and you are back to lowest-common-denominator binaries. For SIMD-heavy numerical code, tensor engines, or anything that dispatches differently on SSE2, AVX and AVX2 or sizes buffers to the cache, a generic binary can leave a lot of performance on the table.

KOVAL separates **hardware knowledge** (collected on the target) from **compilation** (done on a build host), and runs the compilation, which executes untrusted build scripts, in a sandbox.

---

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="img/how-it-works-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="img/how-it-works-light.svg">
  <img alt="How KOVAL works: koval-probe on the target machine sends a hardware profile (KHP JSON) to POST /build on the build host; koval.toml rules and defaults become compiler flags; fetch vendors dependencies in bwrap with an allow-listed network; the build runs in a Firecracker microVM with no network, and only declared outputs leave; a strict extractor collects them; the artifact and its SHA-256 go back to the koval CLI / HTTP. An exact repeat is served from the cache." src="img/how-it-works-light.svg" width="960">
</picture>

1. **Probe.** The probe runs on the target and prints a JSON hardware profile. The format is specified in [hardware-profile.md](hardware-profile.md).
2. **Submit.** The profile, a project Git URL, a ref, and optionally a binary name, a target triple, a recipe and build options go to `POST /build`.
3. **Flags.** The server maps the profile to compiler flags with the project's `koval.toml` or a caller-supplied recipe. A project without rules gets default rules derived from the profile's CPU features (flags that do not change numeric results). See [koval-toml.md](koval-toml.md).
4. **Cache key.** The key is a SHA-256 over canonical JSON of everything that affects the result: build backend, toolchain versions, resolved commit, effective flags/features/environment, normalised profile, target and selection. An exact repeat by the same user is served from that user's own cache.
5. **Sandbox.** Dependencies are vendored in a separate fetch step. The build then runs in its own Firecracker microVM, started through the Firecracker jailer, with no network interface. Only declared outputs leave the VM, through a strict extractor.
6. **Download.** Status, log and the packaged binary come back over the API or the CLI.

### Build backends

| Backend | Detected by | Notes |
|---|---|---|
| Rust (cargo) | `Cargo.toml` | Pinned Rust 1.101.0 toolchain in the guest image. The server accepts the `target` values `aarch64-unknown-linux-gnu`, `armv7-unknown-linux-gnueabihf`, `arm-unknown-linux-gnueabihf` (ARMv6), `x86_64-unknown-linux-musl`, `i686-unknown-linux-musl` and `wasm32-unknown-unknown`; without `target` the build is for the build host's architecture. Dependencies (crates.io only, `Cargo.lock` required) are vendored before the build and built `--offline --locked`. PGO supported. |
| C / C++ | `CMakeLists.txt`, `configure`, `Makefile` | gcc 14 / clang 19 / cmake 3.31 in the Debian guest image, x86_64 and 32-bit x86 (`i686-unknown-linux-gnu`, against Debian 12's libraries), no network while building (what a build would download is named in `[[fetch]]` and fetched before). Flags come from the default hardware rules (`-m...` per CPU feature), followed by the project's `koval.toml` or recipe rules; `-ffp-contract=off` is added when FMA-capable flags are used, so results do not depend on the machine. `meson.build` is recognised but not supported. |

Details: [plugins.md](plugins.md).

### Sandbox and guest images

Each job runs in a KVM microVM (2 vCPUs by default) started through Firecracker's jailer: own chroot, PID and network namespaces, its own uid, cgroup v2 limits, wall-clock timeout. Root is limited to one small helper (`core/sandbox/koval-jail`) that the dedicated `koval` service user may call through sudo.

The guest images are our own: a **Debian 13 (trixie)** root filesystem built with `mmdebstrap` from the signed Debian archive, and a **Linux 6.18** guest kernel built from kernel.org sources with a verified signature and Firecracker's minimal microVM configuration (no modules, no network drivers). The Rust image adds a pinned toolchain whose release manifest signature is verified. The server fails closed: if the sandbox is not configured, jobs fail; there is no fallback to building on the host. See [deployment-firecracker.md](deployment-firecracker.md).

### Users and roles (multi-user)

- **Identity provider (OIDC).** The server is an OIDC resource server and lets nobody in any other way. Users, sign-up, login and roles come from the provider (the installer sets up Keycloak); the built-in roles are `koval-read`, `koval-build` and `koval-admin`. Tokens are verified against the realm's JWKS. By default only **ES384 (P-384)** signatures are accepted; 256-bit curves, `none` and `HS*` are refused. The repository ships a Keycloak deployment (`deploy/keycloak/`: pinned compose file, realm template, signing-key rotation: checked hourly, a new P-384 key every 6 hours).
- **Custom providers and role map (`KOVAL_ROLE_MAP`).** Any OpenID Connect provider works with a root-owned role file ([roles.md](roles.md)), including Google (`"token": "id"`, `"sign_in_algs": ["RS256"]`, people listed by subject) and Microsoft (tested with synthetic tokens in the documented shape, not a real tenant yet). `RS256` is accepted only when explicitly configured for signing in.
- **No API tokens.** When the provider is unavailable, a local break-glass command on the server host creates a short-lived admin token.
- **Per-user data.** Each OIDC subject maps to its own principal, so jobs, webhooks and rate limits are per user; other users' jobs return 404. Administrators see other users' records only under `/admin` and with `--all` in `koval`.
- **Agents and CI** use service accounts of the provider (client credentials), with no prompts.

Details: [auth-keycloak.md](auth-keycloak.md), [roles.md](roles.md).

### CLI: human and agent modes

The `koval` CLI has two renderers over the same typed data (`koval-client`):

- **Human mode** is the default on a terminal: tables and short messages.
- **Agent mode** (`--json` or `KOVAL_OUTPUT=json`, also automatic without a TTY for colour and progress): one JSON document per command, NDJSON for `job wait`; every object has `"schema": 1` and a `"type"`; errors are JSON with a stable code such as `KV-A0002`; the CLI never prompts.
- **Stable exit codes** (0 ok, 1 build failed, 2 usage, 5 policy, 6 auth, 7 not found, 10 infrastructure, 11 rate limited, 12 timeout, ...).
- **Discoverability:** `koval schema` describes commands, exit codes, errors and output types; `koval explain KV-A0002` explains one error code.
- **Login:** `koval login` (Keycloak device flow with PKCE, works over SSH) and `koval logout`; service accounts via `KOVAL_OIDC_CLIENT_ID` and `KOVAL_OIDC_CLIENT_SECRET_FILE`.
- **New commands on this branch:** `koval build --recipe FILE`, `koval plan --recipe FILE`, `koval job status JOB --write-recipe FILE --pin`, `koval log` / `koval log --job ID` / `koval log --all` / `koval log check FOLDER`, `koval install-code`, `koval computer add` / `koval computer list`, `koval guard ...`, and `koval plugin keygen/pack/sign/check`.

Full reference: [cli.md](cli.md).

### Provenance and trust levels

A server with signing keys signs an in-toto / SLSA statement for every finished build with two **post-quantum** signatures (ML-DSA-87 and SLH-DSA-SHA2-256s, both required), records it in its own append-only transparency log and serves it with the public keys; `koval verify` checks the signatures, the SHA-384/512 digests of the artifact and the log inclusion proof. Keys are created by an explicit admin command (and by the wizard for new installations); without them builds finish unsigned. **Not done:** input trust levels in the statement, signed guest images, consistency proofs, a cryptographic bill of materials. See [provenance.md](provenance.md) and [crypto-inventory.md](crypto-inventory.md).

---

## SWARog

KOVAL's companion tool in this repository, in [plugins/swarog/](../plugins/swarog/README.md): a deterministic LLVM pass that lowers x86 SIMD intrinsics (AVX2, SSE4, BMI, AES-NI, ...) to code a weaker CPU can execute, one operation at a time, with no rewriting of source code. It is part of KOVAL's build pipeline for C/C++ and Rust on x86: the server scans the returned binaries against the target CPU and, depending on the `[swarog]` table, rebuilds with SWARog, fails the job or only warns. On this branch, `swarog-as` also replaces 94 general-purpose and SSE3–SSE4.2 instructions in `.s`/`.S` assembly files of C/C++ builds ([assembly.md](../plugins/swarog/docs/assembly.md)); inline assembly and Rust assembly remain out of reach and are in progress. See [koval-toml.md](koval-toml.md) and [plugins/swarog/docs/koval-integration.md](../plugins/swarog/docs/koval-integration.md).

---

## Project integration (`koval.toml` and recipes)

A Rust or C/C++ project may add one file, `koval.toml`, declaring which hardware conditions enable which compiler flags and features. A caller can supply the same format externally with `koval build --recipe FILE`.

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

Reference: [koval-toml.md](koval-toml.md).

---

## Measured results

### llama.cpp on an Ivy Bridge desktop

llama.cpp `b13418` built by KOVAL through the API, in a jailed microVM, for an Intel Core i5-3450 (SSE4.2/AVX/F16C, no AVX2 or FMA), compared with the official release binary's `ivybridge` variant on a ternary 1.5 B model (`llama-bench -t 4`):

| | prompt (pp64) | generation (tg32) |
|---|---|---|
| official release | about 9.1 tok/s | about 6.5 tok/s |
| built by KOVAL | about 21.9 tok/s | about 13.3 tok/s |

Output was byte-identical on four prompts at temperature 0. **Why:** the TQ2_0 dot product has hand-written kernels only for AVX2 and NEON, so both builds run the same portable code. The gain comes **mostly from building locally with a newer compiler** (GCC 14.2 versus 11.4 vectorised the generic loop better); it does **not** come from CPU-specific instruction selection, because the official variant uses the same ISA level. See the [report of 2026-12-17](../archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md).

### x86 coverage snapshot (2026-12-24 / 2026-12-26)

From `site/compat/index.html` (counted over functions that exist for each processor, against Intel XED 2026.11.29):

| Language | Functions | Builds | Sure (bit-exact vs native/SDE or CPU has it) |
|---|---|---|---|
| Rust | 6,317 | 87–88% | 79–80% |
| C | 6,775 | 87–88% | 77–80% |
| C++ | 6,775 | 87–88% | 77–80% |

For Rust on Core 2 specifically: 5,499 of 6,291 functions build (87%), 895 of 1,019 instructions (87%), and 1,301 of 2,046 (63%) of all x86 instructions in Intel's catalogue.

---

## Quick start: the manual way

The full procedure, including the guest images, is in [deployment-firecracker.md](deployment-firecracker.md) and [install.md](install.md). In short:

```bash
# 1. Build the server and CLI
cargo build --release --locked -p server -p koval-cli

# 2. One-time host setup (root): installs pinned Firecracker + jailer and the koval-jail helper
sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64

# 3. Install and start the service (loopback only, user `koval`).
#    The guest kernel and root filesystems must already be in
#    /usr/local/lib/koval/images (or KOVAL_IMAGES_DIR), and their names in
#    /etc/koval/server.env must be right; see the deployment guide.
sudo KOVAL_FETCH_SYSROOT=/usr/local/lib/koval/rust-1.101.0 \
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

`koval job download <job-id> --extract` fetches the result of an earlier build; see [cli.md](cli.md). The same request can be sent without the CLI ([api.md](api.md)).

**Development without the sandbox.** `KOVAL_SANDBOX=host-unsafe-dev cargo run -p server` builds on the host (Rust only, never for untrusted code). The server listens on port 8080 (all interfaces unless `KOVAL_BIND` is set) when run directly, on 127.0.0.1:8090 under the systemd unit and on 127.0.0.1:8731 in `docker-compose.yml`. The Docker image and compose file are meant for development and tests: they do not configure the Firecracker sandbox, so without `KOVAL_SANDBOX=host-unsafe-dev` jobs fail with "sandbox not configured". See [development.md](development.md).

---

## Status

**Works**: implemented and tested in this branch. **Partial**: usable, with the gap named. **In progress**: written in part or being connected; not finished for end-to-end use. **Planned**: not implemented. There is no release and no public server.

| Area | State |
|---|---|
| Installation wizard (`deploy/setup.sh`, [install.md](install.md)) | Works on a clean Ubuntu 26.04: `deploy/test-two-machines.sh` runs it in a fresh VM, and a second one installs a program from it (passed 2026-12-23). Guest kernel and images still built by hand (`core/sandbox/kernel/build.sh`, `plugins/rust/build-rust-image.sh`, `plugins/c/build-c-image.sh`) |
| Probe, hardware profile format (KHP v0), JSON Schema | Works |
| One-command installer (`/install/{project}`, `/forge/install`, `koval install-code`) | Partial: works for projects the server can build; prebuilt probes are unsigned; one-time codes work on this branch. Three measuring levels, up to 5 minutes |
| HTTP API, bounded queue, SQLite, rate limiting, webhooks (HMAC-signed, private target addresses refused), build cache | Works. Every user has an own cache; admins see others only under `/admin` and `--all` |
| Rust backend: vendored dependencies, cross targets, PGO, workspaces | Works for programs from crates.io dependencies |
| C/C++ backend (CMake, autotools, make, `[c] source_dir`; Meson with a block) | Partial: x86_64 and i686; [limits below](#what-builds-today) |
| Sources fetched before build (`[[fetch]]`), recipes (`--recipe`), suggested options | Works in this branch (CLI prints suggestions and `--write-recipe --pin`; the panel shows them in the report of a build) |
| Firecracker microVM sandbox with jailer, own Debian trixie and Linux 6.18 images | Works |
| Default hardware rules for projects without `koval.toml` | Works |
| Sign-in via identity provider (OIDC, ES384 default; Keycloak installed by wizard), `KOVAL_ROLE_MAP`, break-glass | Works for Keycloak and documented Google setup; Microsoft tested with synthetic tokens only. Production Keycloak setup is up to the operator |
| Access requests (`GET /access/request`) | Works: invite, ask, see who asks, in the panel and in `koval` (`koval access`, `koval admin access`). The role itself is written by root or given at the provider. Tested end to end with a stand-in provider, not with a real one |
| Event log (`formats/log`, `koval log`, `server admin log check`, [log.md](log.md)) | Partial: server writes state changes, reads and checks chains; plugin runtime events, settings and fetch details not written yet |
| CLI: human and agent modes, `build`, `login`/`logout`, `schema`, `explain`, jobs, `verify`, `log`, `install-code` | Works |
| Dry run of a build (`POST /plan`, `koval plan`) | Works |
| Live build log (SSE) and job cancel | Works. The dependency fetch is not shown |
| SWARog in C/C++ and Rust builds (x86) | Partial: intrinsics work; AVX-512 coverage is partial. FP16, and AMX in 64-bit Linux programs, work in the development branch (needs new images) |
| SWARog assembly (`swarog-as`, `.s`/`.S` in C, C++ and Rust, [assembly.md](../plugins/swarog/docs/assembly.md)) | Partial: 94 general-purpose and SSE3–SSE4.2 instructions (needs rebuilt images); of inline assembly in C, C++ and Rust blocks of one such instruction; no AVX, no longer inline blocks, no `nasm`/`yasm` |
| CPUID-guard proofs in the ISA scan | Partial: x86-64 guards only; dispatch tables and some flags cannot be proven |
| Link-layer replacements (SWARog Ext, `[swarog_ext] link`) | Partial: C/C++, opt-in, two rules (`ct-memcmp`, `audit-unbounded-copy`) |
| Cache parameters of the target (`[cache] defines`) | Partial: compile-time constants and GCC `--param`; `koval.toml` rules on cache sizes are planned |
| Time-travel test (`[time_travel]`, Y2038 and other clock overflows) | Works |
| Post-quantum provenance, transparency log, `koval verify` | Partial: needs signing keys (wizard creates them on new installs); no input trust levels, signed images or consistency proofs |
| KOVAL Guard (`koval guard`, [guard.md](guard.md)) | **In progress** (G1/G2 being connected; comparing what the server itself runs on is planned) |
| Computer as second factor (`koval computer`, [second-factor.md](second-factor.md)) | **In progress**: add, list and remove a computer, open the administrator's part, approve dangerous acts; ordinary administrator's work does not ask for it yet |
| Root on the server without an administrator (`server admin publisher`, `plugin`, `policy`, `account`, `release`, [emergency.md](emergency.md)) | Works: the running server does it over a local socket, a stopped one by the command itself; `koval` and the panel tell every administrator |
| Dangerous acts (`POST /acts`, [frontends.md](frontends.md)) | **In progress**: programs ask, a person with an added computer approves (`koval approve`), or somebody with a phone code in a panel with a key of its own ([panel.md](panel.md)). The panel was tested with the real server; only OxiTerm, the identity provider and the phone were stand-ins |
| Plugin packages (`formats/plugin`, `koval plugin`) and server plugin store | **In progress**: the CLI packs, signs and checks files; an administrator with an added computer approves publishers and plugins; an enabled language plugin gives the image of its builds, a scanner reads the results, the pass `swarog` gives SWARog; a plugin answers questions at [addresses of its own](plugins.md#the-interface-of-a-plugin) (`koval plugin call`). Other passes and notifiers take part in no build yet |
| Panel (`koval-panel`, [OxiUI](https://github.com/slavek-is-hyperreal/oxiterm)) | Partial: log in, list builds, follow and cancel one, webhooks, accounts (administrators), Guard screen with its exceptions, requests for access, builds of others (on purpose, each reading of a log is written down), what plugins say about a build, install codes, event log; no starting builds ([panel.md](panel.md)) |
| `swarog doctor` | Partial: binaries and their libraries; no core files, source or IR ([swarog-doctor.md](swarog-doctor.md)) |
| GitHub Action [`action/doctor`](../action/doctor/README.md) | Partial: in the repository, not released |
| Keycloak deployment files (compose, realm, key rotation, systemd) | Provided |
| Build images from blocks (Meson and other tools) | Partial: the block `meson` works; others planned ([roadmap](roadmap.md#build-images-from-blocks)) |
| Out-of-process plugins, [OxiScript](https://github.com/slavek-is-hyperreal/oxiterm) plugin | Partial: C, C++ and Rust can be built by authorized [plugins](plugins.md#a-plugin-in-a-build) (tried in microVMs without the jailer); other languages, scanners and OxiScript planned (contract agreed, see [plugins.md](plugins.md#planned-oxiscript-plugin-agreed-with-the-oxiscript-project-2026-12-17)) |
| Source allow-list, reproducible guest images, BOLT, incremental builds, Zig/Go/kernel plugins | Planned ([roadmap](roadmap.md)) |

---

## What builds today

Limits a new user meets first:

- **What is returned.** Cargo binaries; or what a C/C++ project installs: programs, shared and static libraries, headers and pkg-config files (a Makefile without `install`: top-level executables only). Layout in [api.md](api.md). Static libraries with instructions the target lacks are left out of the result, with a warning (no guard can be proven in them).
- **No network while building.** Rust dependencies come from crates.io only and need a `Cargo.lock`. Sources that a C/C++ build would download are named, with a digest or full commit, in `[[fetch]]` of `koval.toml` or a recipe, and fetched before the build ([koval-toml.md](koval-toml.md)); git submodules are fetched only when `koval.toml` or the request asks for them.
- **C/C++ build systems:** CMake, autotools (`configure --prefix=/usr`), plain Makefiles, and Meson on a server with the [block](koval-toml.md#tools-that-the-build-image-does-not-have-image-blocks) `meson` (proven with dav1d for 64-bit x86); their options come from `koval.toml`, a recipe or the request (`cmake_args`, `configure_args`, `make_args`, `meson_args`, `source_dir`). x86_64 and i686 (Debian 12 and newer; see [koval-toml.md](koval-toml.md#32-bit-x86-i686-unknown-linux-gnu)).
- **Compiler flags in Makefile and autotools projects:** the `CFLAGS` KOVAL sets replace a `CFLAGS ?= -O3` or `configure`'s default; `-O2` is added when no level is chosen in `koval.toml`. CMake builds are `Release`.
- **Run-time CPU dispatch** can fail the ISA scan (`KV-B0002`) when the scan cannot prove the CPUID guard.
- A build log over 4 MiB is cut in the middle: its beginning and its end are kept.

### 20 popular projects (2027-01-02, Ivy Bridge)

Built in real microVMs, without changes to upstream source and at the same commits as on 2026-12-25, by a server that was set up like a new
one: C, Rust, the scanner and SWARog as signed plugins, the block `meson` with the real Meson. Each project was first built as it is; then, if it failed
or its program did not run, with exactly the command that KOVAL printed. A short check used each result. The images were made offline for tests from the
same sources of SWARog, not by the image scripts from end to end; Firecracker ran without its jailer.

| Result | Projects |
|---|---|
| **Build as they are (13)** | llama.cpp `b068191`, xxHash `e626a72`, zstd `f8745da` (these three rebuilt with SWARog by themselves), whisper.cpp `96ec4d9`, lz4 `ebb370c`, brotli `eb91887`, SQLite `0587294`, libjpeg-turbo `a09e168`, OpenBLAS `e016600` (static library only, asks the server's CPU without an option), hexyl `0.17.0`, ripgrep `496a9db`, fd `d5e5384`, bat `61398f0` (the last three with a warning: AVX2 code whose CPU test is not proven) |
| **Build with the options KOVAL suggests (3)** | BLIS `e8566eb` (CPU family name), ncnn `404c75f` (leaves out the copies for other CPUs), x265 `b81f650` (subfolder and static library) |
| **Do not build (4)** | dav1d 1.5.5 (Meson builds it, but its AVX2 and AVX-512 code in `.asm` files cannot be proven to be guarded, so it is refused; see below), curl `43f2ebf` (missing OpenSSL development packages), FFTW `7184fc7` (git lacks generated files), BitNet `0b341e5` (its install step asks for a file that is never made; works when built by hand with SWARog) |

dav1d builds with `meson_args = ["-Denable_asm=false"]`, or with `on_violation = "warn"` in a `koval.toml` of its own; both programs decoded two small
AV1 files (8 and 10 bits) to the same bytes as libaom. KOVAL does not suggest that option itself, so dav1d is not counted.

Times and memory on a 4-core i5-3450 with 3 virtual CPUs: most take one half to four minutes; OpenBLAS 12, llama.cpp 28 (two builds and the
scans), ncnn 37 minutes until it is refused and then 5 with the options. The build machine used 0.4 to 2 GiB, for ncnn as it is all of its 4 GiB.

Earlier smaller trials (2026-12-21 to 23) also built Rust crates `regex`, `memchr`, `sha2`, `crc32fast` inside a test program, `hexyl 0.17.0` with one command, and `lz4 1.10.0` for 32-bit x86.

Trials of the same days for an Ivy Bridge CPU, before the 20 projects:

| Result | Projects |
|---|---|
| Built with default options | llama.cpp `b13418`, whisper.cpp 1.9.6, lz4 1.10.0; xxHash 0.8.3 (with SWARog) |
| Built with options in the request | zstd 1.5.7 (`MOREFLAGS=-DDYNAMIC_BMI2=0`), OpenBLAS 0.3.34 (`TARGET=SANDYBRIDGE`, shared libraries) |
| Failed, ISA scan | zstd 1.5.7 with default options |
| Failed, other | BLIS 2.0 (`configure` needs a name), FFTW from git (generated sources missing), dav1d 1.5.5 (Meson), BitNet (submodule, no `koval.toml`) |

---

## Workspace

```
koval/
├── core/         what everybody must trust
│   ├── server/   HTTP API, queue, worker, sandbox, auth, SQLite
│   └── sandbox/  Firecracker jail helper, kernel and guest scripts
├── formats/      what both sides speak
│   ├── plugin/       the plugin file: its format and checks
│   ├── schema/       shared types between probe and server, and the profile JSON Schema
│   ├── provenance/   statements, post-quantum signatures, transparency log proofs
│   ├── log/          event log format, masking, chain checker
│   ├── source/       source URL/fetch rules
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
│   └── swarog/   SIMD laddering LLVM pass, swarog-as, rules and tests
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

KOVAL and the [OxiTerm / OxiUI / OxiScript](https://github.com/slavek-is-hyperreal/oxiterm) repository are developed side by side and use each other:

| Direction | What | Where |
|---|---|---|
| KOVAL → OxiUI | KOVAL's main panel is an OxiUI application (an App Server over KOVAL's JSON API, Keycloak device-flow login). KOVAL depends on OxiUI here. | [auth-keycloak.md](auth-keycloak.md), [OxiUI App Server guide](https://github.com/slavek-is-hyperreal/oxiterm/blob/main/docs/app-server-guide.md) |
| OxiScript → KOVAL | Planned: OxiScript builds run through KOVAL as a build plugin (`oxi build --json`, hardware-aware flags, sandbox, provenance). KOVAL will call the `oxi` tool as an external program; OxiScript itself never depends on KOVAL's code, it only reads the published hardware profile format. | [plugins.md](plugins.md#planned-oxiscript-plugin-agreed-with-the-oxiscript-project-2026-12-17) |
| OxiScript → SWARog | OxiScript's native path (w2c2 → C → clang) can use SWARog to run SIMD code on older CPUs. Planned. | [plugins/swarog/README.md](../plugins/swarog/README.md) |

---

## Documentation

- Installing: [install.md](install.md)
- Running the probe on a target device: [probe.md](probe.md)
- Hardware profile format (authoritative spec, JSON Schema): [hardware-profile.md](hardware-profile.md)
- Adding KOVAL support to a project (`koval.toml`, recipes, `[[fetch]]`): [koval-toml.md](koval-toml.md)
- HTTP API: [api.md](api.md)
- CLI: [cli.md](cli.md)
- How KOVAL works internally: [architecture.md](architecture.md)
- Build backends and plugins: [plugins.md](plugins.md)
- Deploying the Firecracker sandbox and guest images: [deployment-firecracker.md](deployment-firecracker.md)
- Authentication and roles: [auth-keycloak.md](auth-keycloak.md), [roles.md](roles.md)
- Event log: [log.md](log.md)
- Provenance and signatures: [provenance.md](provenance.md), [crypto-inventory.md](crypto-inventory.md)
- In progress: [guard.md](guard.md), [second-factor.md](second-factor.md), [frontends.md](frontends.md)
- Panel: [panel.md](panel.md)
- Texts in other languages: [translations.md](translations.md)
- `swarog doctor`: [swarog-doctor.md](swarog-doctor.md), GitHub Action [action/doctor](../action/doctor/README.md)
- Cache parameters convention: [cacheparams/SPEC.md](../cacheparams/SPEC.md)
- CI, branches and versions: [ci.md](ci.md), [branches-and-releases.md](branches-and-releases.md)
- Measured results (dated reports, archived): [llama.cpp](../archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md), [bitnet.cpp](../archive/2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md)
- Archived report (December 2026): [security-review-2026-12.md](../archive/2026-12-17-security-review-2026-12/security-review-2026-12.md), [SECURITY.md](../SECURITY.md)
- Roadmap: [roadmap.md](roadmap.md)
- Development environment: [development.md](development.md), [CONTRIBUTING.md](../CONTRIBUTING.md)
- SWARog: [plugins/swarog/README.md](../plugins/swarog/README.md), [plugins/swarog/docs/assembly.md](../plugins/swarog/docs/assembly.md)

---

## Name and license

*Kowal* is the Polish word for blacksmith: someone who does not produce generic parts off a shelf, but shapes metal precisely for its intended use. A binary should be shaped for the machine that will run it, not the machine that compiled it.

MIT, see [LICENSE](../LICENSE).
