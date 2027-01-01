# Koval Development Manual

**Target Audience:** New contributor entering the project from scratch.

Welcome, developer! This guide provides everything you need to set up, test, debug, and extend Koval. By following these steps, you will establish a local sandbox environment and gain an understanding of how to implement new features inside the orchestrator.

---

## 1. Local Workspace Overview

Koval is structured as a multi-package Cargo workspace. Here are the core development targets:

* **schema** (`formats/schema/src/lib.rs`): Logicless, shared data contract crate.
* **probe** (`clients/probe/src/main.rs`): Lightweight targets diagnostic agent.
* **server** (`core/server/src/main.rs`): Axum-based HTTP build manager, SQLite manager, and queue processor.
* **client** (`clients/client/src/`): `koval-client`, the typed API client, token sources and renderers used by the CLI.
* **cli** (`clients/cli/src/main.rs`): the `koval` CLI. The full command reference is [cli.md](cli.md).
* **provenance**, **panel**, **doctor**, **cacheparams/rust**, **plugins/swarog/helpers**, **plugins/swarog/rustc-wrapper**: see [architecture.md](architecture.md#workspace-structure).

---

## 2. Bootstrapping Your Development Environment

### Run Automated Workspace Tests
The workspace tests can run in a Docker container with the cross-compilation toolchains (CI runs `cargo test --workspace` directly, see [ci.md](ci.md)). Run:

```bash
docker compose -f docker-compose.test.yml up --build --abort-on-container-exit
```

If all tests pass, your environment is ready.

### Starting a Local Koval Server Sandbox
To test the Axum orchestrator server locally, configure the proper `KOVAL_*` environment variables and start the server package:

```bash
# Set environment flags and run the server crate
KOVAL_DB="koval.db" \
KOVAL_PORT="8080" \
KOVAL_ARTIFACTS_DIR="artifacts" \
KOVAL_QUEUE_CAPACITY="10" \
KOVAL_RATE_LIMIT="20" \
KOVAL_MAX_CONCURRENT_BUILDS="1" \
KOVAL_SANDBOX="host-unsafe-dev" \
KOVAL_OIDC_ISSUER="http://127.0.0.1:1/realms/koval" \
cargo run -p server
```

The server does not start without an issuer. For development one where nothing listens is enough: it is asked only when
an access token arrives. Sign in with break-glass (`cargo run -p server -- admin break-glass --print`, with the same
`KOVAL_DB`) and export it as `KOVAL_TOKEN`. With a real Keycloak use its realm URL. The tests use a stand-in issuer of
their own.

Server settings:

| Variable | Default | Meaning |
|---|---|---|
| `KOVAL_DB` | `koval.db` | SQLite database. |
| `KOVAL_ARTIFACTS_DIR` | `artifacts` | Artifacts, job logs, provenance bundles. |
| `KOVAL_PORT` | `8080` | Listen port; `0` lets the system choose one, which the server prints. |
| `KOVAL_QUEUE_CAPACITY` | `10` | Jobs that may wait; more are refused with 503. |
| `KOVAL_RATE_LIMIT` | `20` | Requests per person and program per 60 s ([api.md](api.md#rate-limiting)). |
| `KOVAL_MESSAGES_LEVEL`, `KOVAL_MESSAGES_FORMAT` | `info`, `text` | The server's messages on stderr ([install.md](install.md#what-the-server-says)). |
| `KOVAL_LOG_STREAMS_PER_USER`, `KOVAL_LOG_STREAMS_TOTAL` | `4`, `64` | Open live-log streams. |
| `KOVAL_MAX_CONCURRENT_BUILDS` | `1` | Builds that may run at the same time. Queued jobs wait for a free slot. |
| `KOVAL_BUILD_TIMEOUT_SECS` | `3600` | Wall-clock limit of one build. On timeout the whole process group is killed. In a VM the limit is at least 30 s, and the jail helper accepts at most 7200 s. |
| `KOVAL_FETCH_TIMEOUT_SECS` | `600` | Time for fetching one source: the project, its submodules and its crates together. |
| `KOVAL_MAX_SOURCE_MIB` | `4096` | Most disk space of one source on the server: checkout, submodules, `.git` and vendored crates together (while they are vendored, a crate counts up to three times). At most 500,000 files. More is `KV-B0011`. |
| `KOVAL_DISK_RESERVE_MIB` | `1024` | Space that stays free on the disks of the database, of the temporary files, of the job images and of the PGO profiles. When less would be left, a fetch, a build in a VM or an upload is refused (`KV-I0001`). A build in a VM needs about 7 GiB and three times its source on top. |
| `KOVAL_MAX_CONCURRENT_PLANS` | `2` | Dry runs (`POST /plan`) that may run at the same time, at most one per user. |
| `KOVAL_PLAN_TIMEOUT_SECS` | `120` | Deadline of one dry run, fetch included (at most 600). |
| `KOVAL_SOURCE_ALLOW_HOSTS` | unset | Hosts, separated by commas, from which sources may be fetched although their address is not public (a git server of your own). See [api.md](api.md#source-addresses). |
| `KOVAL_MAX_SUBMODULE_DEPTH` | `3` | Highest `submodule_depth` a project may ask for in `koval.toml` `[source]` (never above 8). Submodules are fetched only for projects that opt in. |
| `KOVAL_BIND` | all interfaces | Listen address. Use `127.0.0.1` behind a local TLS-terminating proxy (the systemd template does). |
| `KOVAL_TRUSTED_PROXY` | unset | Address of a reverse proxy in front, one IP address (the server does not start with anything else; `koval-server --check-config` says so beforehand): requests from it are counted by the last `X-Forwarded-For` entry (wrong pairing codes, [api.md](api.md#installing-on-another-computer)). |
| `KOVAL_PUBLIC_URL` | unset | Base URL written into install scripts, instead of the request's `Host` header. |
| `KOVAL_PHONE_KEY_FILE` | unset | The key that guards the secrets of the phone codes; not in the folder of the database. Unset: no phone codes ([install.md](install.md#signing-keys)). |
| `KOVAL_PANEL_URL` | unset | Where people reach the panel, `https://host[:port]`; the link in the answer to `POST /acts` ([frontends.md](frontends.md)). |
| `KOVAL_ASK_PROBE_LEVEL` | unset | `1`: the install script asks on a terminal how long the probe may measure, unless `?probe=` sets it. |
| `KOVAL_WEBHOOK_ALLOW_HTTP`, `KOVAL_WEBHOOK_ALLOW_PRIVATE` | unset | Test-only opt-ins for webhook destinations. Never set them in production. |
| `KOVAL_SANDBOX` | `firecracker` | Where untrusted builds run: `firecracker` (microVM through the `koval-jail` helper, see `deployment-firecracker.md`), `direct-dev` (Firecracker without the jailer, development only), `host-unsafe-dev` (cargo on the host, development only, never for untrusted code). Unknown values are refused. There is no fallback from the VM to the host. |
| `KOVAL_FC_KERNEL`, `KOVAL_FC_ROOTFS` | unset | Guest kernel, and root filesystem of the Rust backend (built by `plugins/rust/build-rust-image.sh`). The kernel is required unless `KOVAL_SANDBOX=host-unsafe-dev`: without it every job fails with "sandbox not configured". Without the other, Rust jobs fail with a clear message, unless a [plugin](plugins.md#a-plugin-in-a-build) builds Rust. |
| `KOVAL_FC_ROOTFS_C` | unset | Root filesystem of the C/C++ backend (built by `plugins/c/build-c-image.sh`). C jobs fail with a clear message when unset. |
| `KOVAL_FC_JOBS_DIR` | `/srv/koval/jobs` | Per-job disk images. In `firecracker` mode it must equal `JOBS_BASE` in `/etc/koval/jail.conf`. |
| `KOVAL_FC_VCPUS`, `KOVAL_FC_MEM_MIB` | `2`, `2048` | VM size (1–4 vCPUs, 128–8192 MiB). |
| `KOVAL_FC_BIN`, `KOVAL_JAIL_HELPER` | installed paths | Firecracker binary (direct-dev) and the helper path. |
| `KOVAL_LLVM_PROFDATA` | `llvm-profdata` of the Rust toolchain | `llvm-profdata` used to merge PGO profiles. |
| `KOVAL_OIDC_ISSUER`, `KOVAL_OIDC_*` | (issuer required) | The identity provider, see [auth-keycloak.md](auth-keycloak.md). |
| `KOVAL_PROVENANCE_KEYS_DIR` | `provenance-keys/` next to the database | Provenance signing keys (mode 0700), see [provenance.md](provenance.md). |
| `KOVAL_PROVENANCE_REQUIRED` | unset | `1`, `true` or `yes`: a build that cannot be signed fails instead of finishing unsigned. |
| `KOVAL_BUILDER_ID` | `urn:koval:builder:koval-server` | Builder id written into statements and log checkpoints. |
| `KOVAL_FETCH_SYSROOT` | `rustc --print sysroot` | Pinned toolchain whose `cargo` vendors dependencies in the bwrap fetch phase. Set it for the service user, which has no rustup. |

In sandbox modes, dependencies are vendored first (`cargo vendor` in a
`bwrap` sandbox; `Cargo.lock` required; crates.io only). The build then runs
`--offline --locked` inside the VM. The cache key uses the SHA-256 of the
guest kernel and root filesystem as the toolchain identity, and the SHA-256 of
the running server, so an update starts an empty cache (see
[architecture.md](architecture.md#cache-key-and-optimization-mapping)).

Build commands start with a cleared environment. Only `PATH`, `HOME`,
`USER`, `LANG`, `LC_ALL`, `TMPDIR`, the cargo/rustup variables, the TLS CA
variables (`SSL_CERT_FILE`, `SSL_CERT_DIR`, `GIT_SSL_CAINFO`) and the proxy
variables are passed through. Server settings such as `KOVAL_DB` are never
visible to build scripts.

---

## 3. Step-by-Step Tutorial: Adding a Hardware Parameter

The code excerpts below are simplified: the real `CpuProfile` and `ForgeRule` have more fields (see `formats/schema/src/hardware.rs` and `core/server/src/forge.rs`), and a new profile field also needs a format-spec update in [hardware-profile.md](hardware-profile.md). This tutorial demonstrates how to add a new hardware property — `hyperthreading` detection — to the probe collector and propagate it to the orchestrator.

### Step 1: Add Fields to the Shared Crate
Open `formats/schema/src/hardware.rs` and add the new field to `CpuProfile`. It must have a default: profiles of older probes do not carry it and must still be accepted.

```rust
// formats/schema/src/hardware.rs

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct CpuProfile {
    pub flags: Vec<String>,
    pub cache_topology: String,
    pub core_count: usize,
    #[serde(default)]
    pub hyperthreading: bool, // <-- Add this field
}
```

Update the `CpuProfile` constructor in the unit tests (`test_hardware_profile_roundtrip` in `formats/schema/src/lib.rs`) to avoid compiler errors.

### Step 2: Implement Hyperthreading Detection in Probe
Open [clients/probe/src/cpu.rs](../clients/probe/src/cpu.rs) and implement the hardware inspection routine (e.g. by comparing CPU core topologies in `/sys` or checking processor capabilities). 

Update the `collect` constructor to parse the hyperthreading property:

```rust
// clients/probe/src/cpu.rs
use schema::CpuProfile;

pub fn collect(cpu: usize, core_count: usize) -> CpuProfile {
    let flags = read_cpu_flags();
    let cache_topology = parse_cache(cpu);

    // Simple mock detection: if logical threads are double physical cores
    let hyperthreading = check_hyperthreading_status();

    CpuProfile {
        flags,
        cache_topology,
        core_count,
        hyperthreading, // <-- Assign the new collected field
    }
}
```

### Step 3: Extend Optimization Conditions in Server Forge
Now that the server receives this new hardware parameter inside the JSON `HardwareProfile` payload, you can add a rules compiler matching condition.

Open `core/server/src/forge.rs` and add the field to `ForgeRule`:

```rust
// core/server/src/forge.rs

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ForgeRule {
    pub cpu_flags: Option<Vec<String>>,
    pub min_cores: Option<usize>,
    pub hyperthreading_required: Option<bool>, // <-- Add rule match criteria
    
    pub rustflags: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    pub features: Option<Vec<String>>,
}
```

Then, add the check inside `rule_matches`:

```rust
// Inside rule_matches(...) in core/server/src/forge.rs

// Hyperthreading requirement
if let Some(req_ht) = rule.hyperthreading_required {
    if hardware.cpu.hyperthreading != req_ht {
        matched = false;
    }
}
```

Save all files, verify compilation, and run tests locally:
```bash
cargo test --workspace
```

The server hands out prebuilt probes. After a change of the probe or of `formats/schema/src/hardware.rs` commit it, run
`scripts/build-probes.sh` and commit the new binaries; the CI (`scripts/check-probes.py`) fails until then.

---

## 4. SQLite Schema Verification & Debugging

During development, you may want to inspect databases, check compile states, or add custom test tokens.

Connect to the sqlite database using standard CLI utilities:
```bash
sqlite3 koval.db
```

### Useful SQL Queries

* **View build status of compiled jobs**:
  ```sql
  SELECT id, project, status, queued_at, started_at, finished_at, error_msg FROM jobs;
  ```
  *(Expected status results: `"queued"`, `"building"`, `"done"`, `"failed"`, `"cancelled"`)*.

* **Give somebody access**: do not insert rows by hand. Add them at the identity provider; on the host, `server admin break-glass` makes a short-lived admin token ([emergency.md](emergency.md)).

---

## 5. Using the koval CLI

The `koval` command-line tool provides a quick interface to configure access, monitor jobs, manage webhooks, and administer credentials.

### Configuration (One-Time Setup)

By default, the CLI reads and writes its settings in `~/.config/koval/config.json` (override with `KOVAL_CONFIG`). Configure the CLI tool with your Koval build server details:

```bash
# Set the server location
koval config set-server http://127.0.0.1:8080

# Authenticate using your Bearer token
koval config set-token <admin-token>

# Verify the configured settings
koval config show
```

The full command list is in [cli.md](cli.md#10-complete-command-reference-table).

## 6. Adding a New Cross-Compilation Target

Koval's supported cross-compilation targets are defined in a single file: `core/server/src/targets.rs`. Adding a new target takes four steps and touches `targets.rs`, `Dockerfile` and `Dockerfile.test`. Builds in the Firecracker sandbox use the guest image instead, so the target must also be installed there (`RUST_TARGETS` and the linker table in `plugins/rust/build-rust-image.sh`).

Before starting, verify that:
- A GCC cross-linker package for the target exists in the Debian/Ubuntu apt repositories.
- The Rust target triple is available via `rustup target add <triple>`.

### Step 1: Add the target triple to `targets.rs`

Open `core/server/src/targets.rs` and add the triple to `SUPPORTED_TARGETS`:

```rust
pub const SUPPORTED_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "armv7-unknown-linux-gnueabihf",
    "x86_64-unknown-linux-musl",
    "i686-unknown-linux-musl",
    "i686-unknown-linux-gnu",
    "arm-unknown-linux-gnueabihf",
    "wasm32-unknown-unknown",
    "your-new-triple-here",   // <-- add here
];
```

Then add a branch in `linker_env_for_target` mapping the triple to its linker binary:

```rust
let linker_bin = match triple {
    "aarch64-unknown-linux-gnu"     => "aarch64-linux-gnu-gcc",
    "armv7-unknown-linux-gnueabihf" => "arm-linux-gnueabihf-gcc",
    "x86_64-unknown-linux-musl"     => "musl-gcc",
    "i686-unknown-linux-musl"       => "i686-linux-musl-gcc",
    "arm-unknown-linux-gnueabihf"   => "arm-linux-gnueabihf-gcc",
    "your-new-triple-here"          => "the-apt-linker-binary",  // <-- add here
    _ => return None,
};
```

The `CARGO_TARGET_<TRIPLE>_LINKER` environment variable name is derived automatically
from the triple — you do not need to hardcode it.

Add unit tests for the new triple in the `tests` module at the bottom of the file:

```rust
#[test]
fn test_is_supported_your_target() {
    assert!(is_supported("your-new-triple-here"));
}

#[test]
fn test_linker_env_your_target() {
    let res = linker_env_for_target("your-new-triple-here").unwrap();
    assert_eq!(res.0, "CARGO_TARGET_YOUR_NEW_TRIPLE_HERE_LINKER");
    assert_eq!(res.1, "the-apt-linker-binary");
}
```

### Step 2: Install the toolchain in `Dockerfile`

Open `Dockerfile` and add the apt package to the runtime stage's install block:

```dockerfile
RUN apt-get update && apt-get install -y \
    ...
    the-apt-package-name \       # <-- add cross-linker package
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add aarch64-unknown-linux-gnu \
    && rustup target add armv7-unknown-linux-gnueabihf \
    && rustup target add x86_64-unknown-linux-musl \
    && rustup target add your-new-triple-here    # <-- add here
```

### Step 3: Mirror the change in `Dockerfile.test`

Add the same apt package and `rustup target add` line to `Dockerfile.test`, so
that the container can build for the target. The CI does not use this image.

### Step 4: Run the test suite

```bash
docker compose -f docker-compose.test.yml up --build --abort-on-container-exit
```

All existing tests must still pass. The new target appears automatically in
the `400 Bad Request` validation path — no route changes are needed.

---

### Reference: currently supported targets

| Target triple | Architecture | Use case | Linker package |
|---|---|---|---|
| `aarch64-unknown-linux-gnu` | ARM64 | Raspberry Pi 4, AWS Graviton, Apple Silicon servers | `gcc-aarch64-linux-gnu` |
| `armv7-unknown-linux-gnueabihf` | ARM32 (ARMv7) | Raspberry Pi OS 32-bit, embedded ARM | `gcc-arm-linux-gnueabihf` |
| `x86_64-unknown-linux-musl` | x86_64 musl | Static binaries, Alpine containers | `musl-tools` |
| `i686-unknown-linux-musl` | x86 (32-bit) musl | Old Intel CPUs, netbooks, legacy servers | none (a `gcc -m32` wrapper) |
| `i686-unknown-linux-gnu` | x86 (32-bit), C/C++ projects | The same machines; Rust jobs are built for the musl target | none (the toolchain is in the C/C++ guest image) |
| `arm-unknown-linux-gnueabihf` | ARM32 (ARMv6 hard float) | Raspberry Pi 1, Raspberry Pi Zero (ARMv6) | `gcc-arm-linux-gnueabihf` |
| `wasm32-unknown-unknown` | WebAssembly | Browser and runtime modules | none (installed in the guest image only) |
| `x86_64-unknown-linux-gnu` | x86_64 | What a build without a target is for, named | *(no cross-linker needed)* |
| *(none)* | native | Build box architecture | *(no cross-linker needed)* |

---

## 7. Adversarial review before `main`

A change to one of these parts is attacked by a reviewer who did not write it, before it reaches `main`:

- the **sandbox**: microVM, jail, source fetch, build cache, provenance;
- the **guard**: `swarog doctor` and the server's scan of the results;
- the **SWARog lowerings**. Here the goal is valid code whose result is silently wrong.

The panel, the site, the documentation and the command line are collected and attacked together before a release.

The rules: every finding becomes a regression test; the report also lists the attacks that failed; a list of known attacks
is worked through item by item and grows with each finding; only test copies are attacked, never a live server; and a hole
is described in public only after its fix is deployed (see [SECURITY.md](../SECURITY.md)).
