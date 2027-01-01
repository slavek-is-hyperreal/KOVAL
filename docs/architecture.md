# Koval Internal Architecture

**Target Audience:** Developer curious how Koval works internally.

This document describes the current design. Parts that are designed but not implemented are marked **(planned)**.

---

## The principle: knowledge at the edges, checking in the middle

Each part describes itself, and the middle only knows how to ask (owner, 2026-12-23). A new language, machine or
block of data then brings its own knowledge, and the middle does not change. Trust is the exception: nothing vouches
for itself.

| At the edges: a part says about itself | In the middle: somebody checks |
|---|---|
| a language: how to build me (plugins, step P1) | the sandbox: the build cannot reach anything else |
| the probe: which hardware I have | the scan of the finished program against that hardware |
| a block of data: what can be done with me now (CACHEPARAMS CP6, planned) | it is ready, whole and not taken by another worker (planned) |
| a part or plugin: its texts in every language it knows (`lang/<code>.po`) | the CI: no Polish text is missing, every argument is used |
| a build: how I was made | the signature and the transparency log |

Two costs follow. No part sees the whole, so every decision leaves a trace that can be read later (`koval plan`,
provenance). And asking costs time, so the parts must not be too small. Of every new piece of code we ask: on which side
of this table does it stand? The question "is it C?", still spread over the server, is the main place that does not
follow the principle yet; P1 removes it.

## Map of the folders

```text
core/     server/  sandbox/                        what everybody must trust
formats/  plugin/  schema/  provenance/  lang/     what both sides speak; small, versioned
clients/  client/  cli/  panel/  probe/            speak only through the API
plugins/  c/  rust/  example/  swarog/  doctor/              everything about one language or one tool
deploy/  action/  cacheparams/                     around the parts: installing, the GitHub action, cache sizes
docs/  site/  scripts/  ideas/  archive/           texts and tools of the repository itself
```

**Who may use whom.** "Use" means to depend on a crate, to compile a file in, or to read it from a script or a test.

| From | May use |
|---|---|
| `formats/` | `formats/` |
| `core/` | `core/`, `formats/` |
| `clients/` | `clients/`, `formats/` |
| `plugins/<id>/` | its own folder, `formats/` |
| `deploy/`, `action/`, `cacheparams/` | anything but a plugin |

Nobody uses a plugin, and no plugin uses another: one signed plugin file is built from its own folder and `formats/`
alone, plus inputs from outside pinned by digest. The four parts also do not read `docs/`, `scripts/` or the files of
the root; those folders may read everything, for their job is to check the rest. The server carries the finished
static probes in its own `src/assets/`; `scripts/check-probes.py` compares them with `clients/probe/`.

[`scripts/check-layers.py`](../scripts/check-layers.py) checks this in CI (`--list` shows every use between parts).
Some uses break the rules today: they are listed one by one at the top of the script, each with the task that ends it.
An entry that is no longer needed turns CI red, so the list only gets shorter. A new entry needs a reason that a
reviewer accepts. The script does not see paths put together while a program runs, `cargo -p <name>`, or workflows.

### Adding a plugin (planned)

A plugin file `c` or `rust` builds its language with its own program and description;
one with another id brings a new language ([plugins.md](plugins.md#a-plugin-in-a-build)). Today `c`, `rust`, `swarog` and `doctor` are folders of this
repository that the server and the images still reach into (the list above). The shape a plugin takes:

1. One folder `plugins/<id>/` with `manifest.json`, its code or `image/`, `tests/`, `docs/`, `lang/` and `build.sh`.
2. Crates in it depend only on crates of `formats/` and of the same folder. A rule file or a script that two sides
   need goes to `formats/`, or is a copy that CI compares.
3. `build.sh` works in a copy that holds only this folder and `formats/`.
4. Nothing outside names the folder: the server learns about the plugin from its manifest.
5. Add its crates to `members` in the root `Cargo.toml` and run `python3 -I scripts/check-layers.py`.

## The Whole System on One Page

```text
 PEOPLE AND PROGRAMS THAT ASK                     KOVAL SERVER                       WHERE CODE IS BUILT
 ----------------------------                     ------------                       -------------------
 one OxiUI page: terminal over SSH,
 browser, phone, window
        |
     OxiTerm <--> koval-panel --+
                                |
 people:  koval ----------------+--> core --> HTTP API --> queue --> worker --------> Firecracker microVM
 agents:  koval --json ---------+             |   |                  |  ^             (guest image: Rust or C/C++,
                                              |   |                  |  |              compilers + SWARog plugin,
 target device:                               |   +-- SQLite         |  +-- files --- no network)
 install script -> probe -> profile ----------+   +-- Keycloak       |
                       ^                          (logins, optional) |
                       +-- served by the server                      v
                                                   fetch source -> choose flags for the profile -> cache
                                                   -> build in the VM -> scan the files with the doctor (or in a VM of a scanner plugin)
                                                   -> (SWARog rebuild if needed) -> sign -> artifact, webhook
```

| Part | Directory | Uses | Used by |
|---|---|---|---|
| Hardware profile and request types | `formats/schema/` | | probe, core, server, cli, doctor, panel |
| Probe | `clients/probe/` | schema | the install script on the target device (its static builds are embedded in the server); `koval probe` |
| Server (API, queue, worker) | `core/server/` | schema, provenance, doctor | everything that talks to KOVAL |
| API client | `clients/client/` | schema, provenance | cli, panel |
| Texts for people in many languages | `formats/lang/` | | core, cli, probe, server (the install script); every part and plugin keeps its own `lang/<code>.po` ([translations.md](translations.md)) |
| CLI for people and for agents (`--json`) | `clients/cli/` | core, schema, provenance, probe (`koval probe`) | |
| Updater of the public advisories (`koval-server advisories-update`, its own user and systemd timer) | `core/server/src/advisories/update.rs`, `deploy/systemd/` | OSV | KOVAL Guard in the server (`core/server/src/guard.rs`), which only reads the copy ([guard.md](guard.md)) |
| **The panel** (GUI) | `clients/panel/` | core, schema; drawn by OxiTerm | |
| Interface of a plugin (`/plugins/<id>/api/...`: a file of the package, or what was recorded of a build; no plugin code runs) | `core/server/src/routes/plugin_api.rs` (rights, in this order: plugin, route, action, build, data), `core/server/src/plugins/api.rs` (data) | `formats/plugin/` | cli (`koval plugin call`) |
| What a plugin package holds (`koval plugin check`): images unpacked in a sandbox, every file read, findings | `formats/plugin-check/` | provenance | cli |
| Encryption of every outgoing connection (which key exchanges are accepted) | `formats/tls/` | aws-lc-rs | client, cli, panel, server ([crypto-inventory.md](crypto-inventory.md)) |
| Signatures and transparency log | `formats/provenance/` | | server, core, cli |
| `swarog doctor` (what instructions does this file need?) | `plugins/doctor/` | schema | server, as the scan after a build; people and CI (`action/doctor`) |
| SWARog (replaces missing x86 instructions, LLVM plugin) | `plugins/swarog/` | LLVM | the guest images, or as the plugin `swarog` a disk of the build VM |
| CACHEPARAMS (cache sizes at compile time and run time) | `cacheparams/` | | programs that adopt it; the server passes the values as definitions when a project sets `[cache] defines = true` |
| Guest images, sandbox, Keycloak, systemd | `deploy/` | swarog | the host |
| Website | `site/` | support tables of swarog, the roadmap | |
| Old files and dated reports; nothing there describes the present | `archive/` | | |
| Brand book, marks, colours and type (`tokens.json`) | `docs/brand/` | | the Keycloak login theme (`deploy/keycloak/themes/koval`); the site and the panel still keep their own copies |

**Where does a new feature go?** The decision is made in `core/server/`, its data types in `formats/schema/`, one API route in
`core/server/src/routes/`, one call in `clients/client/`, and then a screen in `clients/panel/` and a command in `clients/cli/`. The panel and the
CLI decide nothing themselves.

---

## Workspace Structure

Koval is a Cargo workspace:

- **schema** (library): shared data types (hardware profile, job requests). Both the probe, which runs on small target devices, and the server use the same compiled contract. The profile format is specified in `hardware-profile.md`.
- **probe** (library and binary): runs on the target device, inspects the local machine (CPU flags, RAM, disk, memory latency and bandwidth, NUMA, cache topology, graphics cards; three levels of measuring) and prints a JSON hardware profile (`probe.md`).
- **server** (binary): the Axum HTTP API, authentication, the bounded queue, the worker, the build backends, the Firecracker sandbox driver and SQLite state.
- **client** (library, `koval-client`): the typed client for the server API, the token sources (environment token, stored config, Keycloak device flow, service account) and the error catalogue. The human and agent renderers are in `cli/`. The CLI is a thin layer over it, and so can other clients be.
- **cli** (binary `koval`): command line for configuration, login, tokens, `build`, jobs (including `job wait`, `job log`, `job download`, `job cancel`), webhooks, PGO, `plan` (dry run), `verify` and the machine-readable `schema` and `explain` commands. See `cli.md`.
- **provenance** (library, `koval-provenance`): canonical JSON, the in-toto/SLSA statement, post-quantum signing and verification, Merkle log proofs; used by the server and the CLI (`provenance.md`).
- **tls** (library, `koval-tls`): the one configuration of outgoing TLS. Every HTTP client is built with `.use_preconfigured_tls(koval_tls::config())`; no other provider is compiled in, so a client without it panics or, where mail is set up, gets the settings of mail.
- **panel** (binary `koval-panel`): the App Server of the OxiUI panel (`panel.md`).
- **doctor** (`swarog` binary and library, crate `swarog-doctor`): finds instructions a target CPU lacks; its feature table and guard proofs are also used by the server's scan (`swarog-doctor.md`).
- **cacheparams/rust**, **plugins/swarog/helpers**, **plugins/swarog/rustc-wrapper**: the cache-parameters reference crate, SWARog's bitcode helpers and the `RUSTC_WRAPPER` of the Rust guest image.

Also in the repository: `core/sandbox/` (Firecracker helper and guest start scripts), `plugins/c/` and `plugins/rust/` (guest images and build scripts), `deploy/` (installer, systemd unit, Keycloak deployment) and `plugins/swarog/` (a separate LLVM tool, see below).

---

## System Data Flow

```text
 Target device                      Koval server (host)                          Sandbox
 -------------                      -------------------                          -------
 probe -> profile JSON
        --- POST /build ------>  1. authenticate (JWT of the provider, or break-glass)
                                  2. rate limit (per principal and program), validate request
                                  3. save job "queued" in SQLite, push to bounded queue
                                  4. worker pops the job (up to KOVAL_MAX_CONCURRENT_BUILDS)
                                  5. fetch: clone the requested ref (git, isolated, time-limited); with [source] submodules = true also the submodules, at the pinned commits (the request's `submodules` wins over the file)
                                  6. evaluate koval.toml rules, or the default hardware rules
                                  7. choose a backend (Cargo.toml -> Rust, CMake/Meson/configure/Makefile -> C/C++)
                                  8. compute the cache key; on a hit in the own cache copy that artifact, done
                                  9. fetch the sources of [[fetch]] (C/C++), or vendor dependencies (Rust: bwrap on the host; crates.io only: downloaded from Cargo.lock alone, then vendored without network; interim, to move into a VM)
                                 10. build ------------------------------>  Firecracker microVM, no network,
                                                                            own uid, cgroup limits, timeout
                                 11. collect: strict extraction of declared outputs  <------------ (one raw output disk)
                                     x86: scan of the programs and any SWARog rebuild, as the [swarog] policy says
                                 12. pack tar.gz, SHA-256, store artifact, sign provenance (when keys exist),
                                     status done/failed/cancelled, webhooks
        <-- GET /build/:id/status, /log, /binary
```

The server never runs build scripts of a project on the host in the default mode. `KOVAL_SANDBOX` is `firecracker` (default), `direct-dev` (Firecracker without the jailer) or `host-unsafe-dev` (cargo on the host, development only). If the sandbox is not configured, jobs fail; there is no fallback from the VM to the host.

---

## Build Backends

The worker calls a `BuildBackend` trait (`core/server/src/backend/mod.rs`): `detect`, then `build`. The core keeps clone and checkout, configuration evaluation, PGO bookkeeping, packaging, hashing, the cache, artifacts and webhooks; a backend maps the computed flags onto its toolchain. Two backends exist:

- **Rust** (`backend/rust.rs`): vendored dependencies, `cargo build --release --offline --locked` inside the VM, workspaces and binary selection, cross targets, PGO.
- **C/C++** (`backend/c.rs`): CMake, Meson, autotools and plain Makefile projects, x86_64 and 32-bit x86 (i686), no network at all. See `plugins.md`.

The core computes flags and checks results for both. **What builds in the VM** is the server's own script, or an enabled plugin ([plugins.md](plugins.md#a-plugin-in-a-build)): a plugin `c` or `rust` gives the image, the program that builds (it gets one JSON request, `formats/plugin/PROTOCOL.md`) and the description of the language (which files, targets, options). KOVAL itself fetches the crates of a Rust project before. A plugin with another id brings a new language, such as `plugins/example`.

---

## Sandbox and Guest Images

Every job gets its own Firecracker microVM, started by the Firecracker **jailer** through one small root helper (`core/sandbox/koval-jail`) that the dedicated `koval` service user may call through sudo. Isolation per job: KVM, Firecracker's default seccomp filters, a jailer chroot with only the job's images (root image read-only), a private uid from a reserved range, new PID and empty network namespaces, no NIC in the guest, cgroup v2 limits (`cpu.max`, `memory.max`, `pids.max`), rlimits and a wall-clock timeout. The only data leaving the VM is one raw output disk, extracted on the host with a strict extractor (regular files and directories, size caps, no links or absolute paths). Details and the one-time setup: `deployment-firecracker.md`.

The guest images are our own: a Linux 6.18 kernel from kernel.org sources (signature verified, no modules, no network drivers) and Debian 13 (trixie) root filesystems built with `mmdebstrap` from the signed archive: a Rust image (pinned Rust toolchain, verified against the signed release manifest) and a C/C++ build image with the SWARog plugin (`plugins/rust/build-rust-image.sh` and `plugins/c/build-c-image.sh`; the kernel is described in `deployment-firecracker.md`, its build script is not in the repository yet). The image actually booted is part of the cache key. Tools that an image does not have come as **blocks**: read-only squashfs files of the server, each one more disk of the VM, whose `usr` the guest lays over `/usr` (`deploy/blocks/build.sh` makes them out of Debian packages that fit the image). Signing the images with the post-quantum keys is **(planned)**, see `provenance.md`.

---

## Authentication, Authorization and Rate Limiting

There is one way in, an OpenID Connect identity provider, and one exception:

- **Access tokens (JWT).** The server is an OIDC resource server: JWKS is fetched from the issuer's discovery document and cached, signature (ES384 only; `KOVAL_OIDC_ALGS` cannot enable 256-bit curves, `none` or `HS*`), `iss`, `aud`, `azp`, `exp` and `nbf` are checked, and the client roles `koval-read`, `koval-build`, `koval-admin` (Keycloak's `resource_access` claim) map to permissions. Each `sub` is a row in `tokens`, so jobs, webhooks and rate limits keep one integer owner key per user. See `auth-keycloak.md`.
- **Break-glass.** `server admin break-glass`, run on the host, creates an expiring admin token that needs no provider. The database keeps an indexed lookup id and a SHA-256 hash.

- **Root on the server** ([emergency.md](emergency.md)): the dangerous acts of `core/server/src/acts/` without an
  administrator, from `core/server/src/emergency/`. While the server runs, `server admin` only talks to it, over the socket
  `<KOVAL_DB>.admin`, where the kernel says who is calling and only root is answered; a stopped server is worked for by the
  command itself, under the server's lock and as the service's user. Never both. The acts, their texts and their one
  transaction are the same ones that a person approves.

The server does not start without an issuer. API tokens of earlier versions are switched off at start.

Jobs are owned by their principal; another principal's job returns 404, also to an administrator. Things of others stand only under `/admin/...` and need the scope `all` of the route's action; the server does not start with a row of its route table that breaks this rule (`core/server/src/routes/table.rs`). A sliding-window rate limiter in SQLite (60 s window) answers `429` when exceeded.

---

## Database

An embedded SQLite database (`KOVAL_DB`):

1. **tokens**: principals of the identity provider and break-glass rows (and the switched-off API tokens of earlier versions) (`subject`, `oidc_admin`), active/revoked state, admin flag.
2. **jobs**: every request: project, ref, the serialized hardware profile, status (`queued`, `building`, `done`, `failed`, `cancelled`), job type (`standard`, `pgo_instrument`, `pgo_optimize`), `cmake_args`, the other build options of the request, `binary`, `package` and target (`request_json`, written last), the commit the worker built (`resolved_commit`), error text, artifact path.
3. **pgo_profiles**: the instrumented job, the directory of its uploads and the merged `.profdata` of the last successful one.
4. **artifacts**: checksums, sizes and paths of packages.
5. **rate_limit**: request timestamps per principal and program.
6. **webhooks**: receiver URLs and HMAC secrets per principal.
7. **user_cache**: owner (a row of **tokens**) and cache key to a completed job id. Databases of earlier versions also keep `build_cache`, the cache that all users shared; it is not read.
8. **guard_jobs**, **guard_lists**, **guard_exceptions**, **guard_alerts**, **guard_known**, **guard_server**: the verdict of KOVAL Guard and the list of parts of every job, what is accepted for a time, known advisories in finished builds, and what the advisories once said about parts used here ([guard.md](guard.md)).
9. **transparency_log** and **log_checkpoints**: the append-only Merkle log of signed statements and its signed tree heads (`provenance.md`).
10. **notice_inbox**, **notices**, **notice_choices**, **notice_people**, **notice_mails**, **notice_acts_seen**: what happened and is still to be told (written by triggers of the other tables, in the same transaction), what each administrator was told, how they want it, the address the provider vouches for, and which dangerous acts they have looked at ([notices.md](notices.md)); **mail_outbox**: letters that wait. One thread hands out (`core/server/src/notices.rs`), one task sends (`mail.rs`); no request and no build waits for either.

`jobs.build_metadata_json` holds a finished job's build metadata (today the SWARog decision, the host ISA scan and what was lowered), returned as `build_metadata` by the status endpoint.

---

## What a Restart Does

The queue, the running builds, cancel requests and live logs are in the memory of one process. At start the server
settles what the database still shows as unfinished (`core/server/src/recovery.rs`), before it accepts requests:

| Job at start | What happens |
|---|---|
| `queued` | goes back into the queue, oldest first; these jobs do not count against `KOVAL_QUEUE_CAPACITY` |
| `queued`, but the row does not hold the whole request (recorded by an older server, or half written) | `failed`, `KV-I0001`: it is never built as something else |
| `queued`, and the account is blocked or expired | `failed`, not started |
| `building` | `failed`, `KV-I0001`: the project is not at fault, start the job again |
| `building`, and a revocation was stopping it | `cancelled`, `KV-C0001` |
| `done`, `failed`, `cancelled` | unchanged |

A webhook for a job ended this way is sent at most once: delivery is not stored, so a server that stops during it
does not send again. A stop by systemd changes no row; the next start does.

The work directories of finished jobs of this database are removed (build and metadata directories in the temporary
directory, job directories in `KOVAL_FC_JOBS_DIR`). Links are not followed and other directories stay. Checkouts of
`POST /plan` left by a crash are not removed.

One database has one server: the server holds a lock on `<KOVAL_DB>.lock`, and a second one on the same database ends
at start without touching any job.

---

## Cache Key and Optimization Mapping

`recipe.rs` decides for each table whether the project's `koval.toml` or the recipe of the request is read; every parser gets its text from there. `forge.rs` evaluates the `[[rules]]` of that file against the hardware profile (CPU flags, cores, RAM, GPU, io_uring, ...) and collects `rustflags`, `cflags`, `cxxflags`, `ldflags`, `env` and `features`. When a project has no `koval.toml`, `hwdefaults.rs` derives default rules from the profile's CPU features (flags that never change numeric results). For C/C++ builds `-ffp-contract=off` is added with FMA-capable flags.

The cache key is the SHA-256 of canonical JSON over every input of a build. It is computed in the worker after the source is resolved, and `POST /plan` computes the same one. Instrumented PGO builds are never cached.

| Input of a build | Where it is in the key |
|---|---|
| the source: project URL, resolved commit (never a branch name), submodules (path, URL, commit) | its own fields; dependencies of a Rust project are fixed by the committed `Cargo.lock` |
| what was asked: job type, target, `binary`, `package`, the normalised profile | its own fields |
| `koval.toml` rules and default hardware rules: flags, features, environment | the effective values |
| CMake, `configure`, `make` and Meson arguments, `binaries`, `[time_travel]`, SWARog Ext rules, the SWARog plan (policy, opt-ins, target features, plugin identity) | their own fields |
| PGO profile | the hash of the merged profile |
| guest kernel and root filesystem (compilers, SWARog plugin), or in its place the digest of the language plugin whose image is used; without a VM the versions of `rustc` and `cargo` | the toolchain field |
| blocks: tools laid over the root filesystem (`[image] blocks`, `core/server/src/blocks.rs`) | the SHA-256 of each one's file, in the toolchain field |
| everything compiled into the server: guest init and build scripts, time-travel and link scripts and rules, the output extractor, the scan and its verdict, packing, the flags the server adds (PGO, `-ffp-contract=off`, ...) | the SHA-256 of the running executable (`core/server/src/buildid.rs`) |
| the jail helper `koval-jail` and `/etc/koval/jail.conf` (jailed VM mode, the default) | their SHA-256 |
| the `cargo` that vendors dependencies (`KOVAL_FETCH_SYSROOT`; Rust in a VM) | its SHA-256 |

**Not in the key:** the policy and the verdict of KOVAL Guard (every job is judged, also one that the cache answers), the host's own tools (`bwrap`, `git`, `tar`, `cp`, `python3`, `mkfs.ext4`, `unsquashfs`, `sudo`, `prlimit`), Firecracker and the jailer (the virtual machine monitor, not a compiler; `setup-host.sh` installs a pinned version), and the VM's size (`KOVAL_FC_VCPUS`, `KOVAL_FC_MEM_MIB`). Updating one of them alone keeps the cache.

**Every user has an own cache.** The owner is not an input of the key: the key is in the plan and in the signed statement, and says nothing about who asked. It is the first half of the primary key of **user_cache**, so a lookup cannot be made without it and one user's entry never replaces another's. The owner is the principal row that already owns jobs: one per Keycloak `sub`, one per legacy API token. The cost is that the same program is built once per user.

**After an update of the server the cache starts from zero:** a program stored by another server build is never served to a new request, so the first build of each project is slower again. A restart of the same executable keeps the cache; a rebuild of the same source can give another executable and so another cache. Nothing is deleted: old entries and archives stay on disk, and their jobs' files can still be downloaded. Going back to exactly the old executable makes its entries match again.

---

## Webhooks

After a job becomes `done`, `failed` or `cancelled`, the worker sends an HMAC-signed `POST` (signature over `timestamp.body`, `X-Koval-Timestamp`) to the principal's webhooks. Unless the server allows otherwise for development (`KOVAL_WEBHOOK_ALLOW_HTTP`, `KOVAL_WEBHOOK_ALLOW_PRIVATE`), destinations must be `https`, are checked against loopback, private and metadata ranges after DNS resolution, the connection is pinned to the checked address, and redirects are not followed.

---

## Where SWARog Fits

`plugins/swarog/` is a separate LLVM pass plugin that lowers SIMD intrinsics to what a weaker CPU supports (see `plugins/swarog/README.md`). For **C/C++** builds it is integrated (`core/server/src/swarog.rs`, design in `plugins/swarog/docs/koval-integration.md`):

- The C/C++ guest image carries the plugin, built inside the image against the image's own clang 19 (`plugins/c/build-c-image.sh`), and wrapper compilers that load it.
- After every x86 C/C++ build the worker disassembles the returned binaries **on the host** (iced-x86) and compares them with the profile.
- Under `[swarog] enable = "auto"` (the default for C/C++), a build with instructions the target lacks is rebuilt once with SWARog. A build that still does not fit fails with `KV-B0002` unless the project accepts it with `on_violation = "warn"`.
- The pass's per-module reports are recorded as guest claims in the job's build metadata, next to the trusted scan and the plugin identity from the image.

- Instructions proven to run only after a CPUID test of the feature they need (`swarog doctor` guard level 2, run by the server in a child process with time, memory and output limits) are accepted and recorded; unguarded and unprovable ones count as before (`core/server/src/isaguard.rs`). `[[swarog.exception]]` (file glob, allowed features, required `reason` and `until`) is deprecated and remains for what cannot be proven; covered findings become warnings, and an expired date fails with `KV-B0004`.
- The same child process reads everything else the server wants to know of the returned files: the scan, the library versions of a 32-bit build, the pass's reports, the call sites of link rules. It gets a directory and a question and prints one JSON answer of at most 32 MiB, with 900 seconds and 4 GiB for each question; the server decides. When it does not finish, the files count as not checked, never as clean.

Rust builds go through the same policy and scan, but without a `[swarog]` table the default is `"scan"`: instructions the target lacks only give a warning. For Rust a `RUSTC_WRAPPER` in the Rust guest image loads the plugin for target crates (`plugins/swarog/rustc-wrapper`, built by `plugins/rust/build-rust-image.sh`).

### Submodules

`[source] submodules = true` makes the fetch phase (`core/server/src/submodules.rs`) fetch each submodule on the host, at the commit the parent pins, recursively up to `submodule_depth` levels (capped by `KOVAL_MAX_SUBMODULE_DEPTH`, default 3). `.gitmodules` is untrusted input: URLs must pass the rules of project URLs (below), paths must be plain relative paths, and `update` commands are refused (`KV-B0005`; too deep is `KV-B0006`). Path, URL and commit of each submodule go into the job's `build_metadata` and into the cache key. Submodules are off by default, so existing projects fetch exactly what they did before. A build request can turn them on or off (`submodules`).

`[[fetch]]` names the sources that a C or C++ build would download (`core/server/src/fetched.rs`). They are fetched after the cache lookup, checked against the digest or commit of the table, and unpacked in a sandboxed child of the server with the strict tar reader of `formats/source`, which `koval` uses for build results too. The build VM gets them beside the project.

### Source addresses

`core/server/src/source.rs` is the one check of where the host may fetch from, for projects, submodules and `[[fetch]]`: `https`, no credentials, a public address (the list of non-public ones is shared with the webhooks) unless the host is in `KOVAL_SOURCE_ALLOW_HOSTS`. `git` gets the checked addresses (`http.curloptResolve`), may use only `https` and follows no redirect. `hostgit.rs` starts every `git` of the server, without any configuration of the computer, and `room.rs` holds the limits that the source, its submodules and its crates share (size, files, time) and the free disk space that must remain. To fetch by name the host needs git 2.37 or newer. The rules for a user are in [api.md](api.md#source-addresses).

### Dry run

`POST /plan` (`koval plan`) answers what a build request would do. The steps from the URL check to the cache key are two functions in `core/server/src/planning.rs` (`checkout`, `plan`) that the worker and the endpoint share, so a plan cannot drift from the build; `core/server/src/plan_report.rs` turns their result into the answer. It runs synchronously with its own concurrency limit and deadline, stores nothing and runs no code of the project.

---

## Planned Components

- **Rest of provenance** (`provenance.md`, "Deferred"): input trust levels, signed guest images, consistency proofs, CBOM.
- **Out-of-process plugins** and a shared LLVM link layer (LTO, PGO, BOLT).
