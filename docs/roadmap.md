# Koval Roadmap

This is the **binding plan** of the project: it holds the current version of every decision about direction, scope and policy. When an older plan, an issue or an idea note disagrees with it, this document wins; superseded decisions are replaced here, not kept side by side. Idea notes in `ideas/` are proposals until they appear here. MIT license: everything here is open for contribution.

Status words: **done** is implemented and tested; **next** is what should exist before calling this v1; **later** is longer term or speculative.

---

## Decisions in force

**Branches and versions** (2026-12-21): `dev` for continuous work, `test` for
a state proposed for `main`, `main` moved only by the `promote` workflow when
every required check passed on `test` (fast-forward only). Semantic
versioning `v0.MINOR.PATCH` with one version for the KOVAL workspace and its
own for SWARog; contracts keep their own numbers; releases from `main` only,
with the owner's approval (`branches-and-releases.md`).

**Pledge (2026-12-18): Koval's core, SWARog and every item of this roadmap
stay under the MIT licence, permanently. The licence of the core will not be
changed. Paid offerings, if any, are services around the open code
(deployment, support, hosting, keys and signatures, compliance reports),
never a closed or relicensed core.**

The current version of each decision; the date is when it was last changed.

**Architecture**

- **Koval is a layer, a language is a plugin** (2026-12-16). Core: API,
  authentication, queue, probe, hardware profile format (KHP), sandbox,
  cache, artifacts, PGO workflow. A language plugin detects and builds
  (`koval-plugin detect|build`, JSON in and out, a manifest with supported
  KHP versions and capabilities), runs inside the same sandbox, and its image
  version and digest are part of the cache key. The current Rust and C/C++
  backends are in-process; the out-of-process protocol is next
  (`plugins.md`).
- **Two layers for LLVM languages** (2026-12-16): a thin adapter per
  language (detection, CPU flags at the front end, bitcode for LTO) plus a
  shared LLVM link layer (LTO, PGO, later BOLT for the hardware profile),
  also for mixed Rust and C programs. LLVM IR alone is not enough: some
  CPU-dependent choices are made before IR, bitcode is not compatible across
  LLVM versions, standard libraries are precompiled, build systems drive
  compilation themselves, and not every language uses LLVM.
- **Languages** (2026-12-16): Rust, C, C++ and Zig, plus the Linux kernel as
  its own plugin; Go later.
- **Default hardware rules** (2026-12-17): projects without `koval.toml` get
  flags that never change numeric results; opt out with
  `[defaults] hardware = false`.

**Security and supply chain**

- **Git submodules are opt-in, depth capped by the admin** (2026-12-18):
  `[source] submodules = true` in `koval.toml` (default off), with
  `submodule_depth` (default 1) up to `KOVAL_MAX_SUBMODULE_DEPTH` (default 3,
  set by the server admin). Fetched on the host in the fetch phase at the
  commits the parent pins, every URL under the same https-only rule as
  project URLs, `update` commands refused, each submodule recorded in the
  provenance and the cache key.

- **Sandbox** (2026-12-17): every build in its own Firecracker microVM via
  the jailer, no network during the build, dependencies fetched beforehand
  in a separate controlled phase, one output channel with size limits and
  checksums, fail-closed. Current state: the fetch phase runs in bwrap on
  the host (crates.io only); a fetch VM and the source allow-list are next. Guest images are our own (Debian 13, Linux 6.18).
- **Everything from a user's project is untrusted** (2026-12-16); the build
  VM is a block nothing leaves sideways; plugin and tool images are signed
  and verified before start.
- **Trusted build server** (2026-12-16): source allow-list, hermetic builds,
  signed provenance per artifact, `koval verify`.
- **Signatures are post-quantum** (2026-12-18, replaces the earlier hybrid
  Ed25519 + ML-DSA proposal): ML-DSA-87 + SLH-DSA for Koval's own
  signatures. **256-bit elliptic curves (P-256, Curve25519/Ed25519,
  secp256k1) are treated as broken**; P-384 is interim only, with fast key
  rotation (Keycloak token keys: ES384, rotated every 6 hours).
- **Input trust levels** (2026-12-18): upstream releases signed with weak
  keys are still accepted and checked, never as the only evidence; every
  input records `strong` / `pinned` / `weak` / `none` (`provenance.md`).
- **A project's `koval.toml` cannot set `PATH`, any `LD_*` variable or the
  server's own `KOVAL_*` settings** (2026-12-18), as defence in depth even
  though builds run in a VM (`koval-toml.md`).
- **Unfixed vulnerabilities are not described publicly** until fixed.
- **Permissive licences only** (MIT, Apache-2.0, BSD, ISC, Zlib; from
  2026-12-18 also NCSA, Apache-2.0 WITH LLVM-exception and UPL-1.0). Code
  taken from such projects keeps its copyright and licence notice and is
  listed in `THIRD_PARTY_NOTICES`. Copyleft and closed code may only inspire.
  **Known licence exceptions** (2026-12-18): a dependency under another
  licence is accepted only per crate, with a written reason and review date,
  in `deny.toml` and here; never copyleft for code compiled into Koval's
  binaries. Current list: `webpki-roots` (Mozilla root certificates as data,
  CDLA-Permissive-2.0).
- **Cache sharing between users is configurable** (2026-12-18): the instance
  administrator sets the scope per instance and per project: `user` (only
  the requester), `org` (one organisation / Keycloak group), `instance`, or
  `public` (open-source projects only). Default: `user`. The scope is part of
  the cache lookup, never only of the result filter, so a build of another
  scope is never served or even confirmed to exist. In the code today: `user`
  only (2026-12-24, every user has an own cache). The other scopes, and the
  administrator's separate access through the API, are not built.
- **Own transparency log, crypto-agile** (2026-12-18): an append-only Merkle
  log of build provenance, designed after Certificate Transparency / Trillian
  / Rekor (Apache-2.0, may be reused with notices) but not using Rekor's
  ECDSA P-256. Every entry, checkpoint and signature carries an algorithm
  identifier; signing and hashing sit behind one interface, so algorithms can
  be replaced without rebuilding the log: today ML-DSA-87 + SLH-DSA for
  signatures and SHA-384/SHA-512 for the tree, later others; old checkpoints
  can be countersigned with new algorithms, and a verifier accepts only the
  algorithms its policy allows. The Merkle tree itself is hash-only, so it
  stays sound against quantum attacks as long as the hash does.

**Users and interfaces**

- **Multi-user from the start** (2026-12-17); identities, sign-up (including
  Google) and roles come from Keycloak (2026-12-18), which runs next to Koval,
  starts and stops with it, and is reachable only locally.
- **One `koval` CLI with two renderers** (2026-12-18): human and agent mode
  (`--json`, NDJSON, stable exit and error codes, no prompts); the human
  mode never shows data that is not in the JSON.
- **The main panel is an OxiUI application** (2026-12-18), updated as OxiUI
  evolves.

**Relations with OxiScript** (2026-12-16, contract 2026-12-17)

- OxiScript never depends on Koval's code; it reads the published KHP
  format. Koval calls the `oxi` tool as an external program
  (`oxi build --json`).
- For OxiScript only flags that do not change computed results are allowed
  (no `-ffast-math`, `-ffp-contract=fast`, `-ffinite-math-only`, no denormal
  mode changes, no x87); a future exception is code OxiScript marks as
  allowing approximation.

**SWARog** (2026-12-18)

- **ISA exceptions only with reason and expiry** (2026-12-18): the default
  stays `on_violation = "error"`. A project may accept findings in named
  files with `[[swarog.exception]]` (file glob, allowed features), and the
  server refuses an entry without both `reason` and `until`. `until` is a
  date or a roadmap item; the one in use is "until `swarog doctor`
  recognises CPUID guards (Binary insight 1)". Covered findings are warnings
  recorded with their reason and until; an expired date is an error
  (`KV-B0004`). The exception exists because the scan cannot see CPUID
  guards (for example the `lzcnt` in bitnet.cpp's miniaudio); it should
  disappear when Binary insight item 1 marks sites `guarded`.
- **Guard detection replaces the exception** (2026-12-21): the scan uses the
  doctor's proofs; `[[swarog.exception]]` is deprecated (see SWARog integration).
- Hard lowerings may be written as Rust `no_std` helpers shipped as LLVM
  bitcode (one build per LLVM major with the Rust release on that major),
  bit-exact with the processor per Intel's documentation, or per the
  hardware's result under Intel SDE where the documentation only gives a
  bound; freestanding (no panics, allocation or libc). A generated support
  matrix (intrinsic × rung × LLVM version → native / lowered / helper /
  refused / not in this LLVM / untested) is maintained and tested
  (`ideas/swarog-helpers-in-rust.md`).
- Mechanical lowering only; no AI rewrites code. Intel and AMD documentation
  is cited, never stored in the repository. One plugin build per LLVM major
  from 16 up. Work goes in doc-driven packages; the acceptance test is
  Microsoft's bitnet.cpp on an Ivy Bridge (`plugins/swarog/README.md`).

---

## Done

- **Probe and hardware profile.** CPU flags, cache topology, memory bandwidth and latency, storage stack, GPU through Vulkan, NUMA, frequencies, kernel version. The format is specified in `hardware-profile.md` (KHP v0, with a JSON Schema).
- **Server.** HTTP API, bounded queue, async worker, SQLite state, rate limiting, webhooks (HMAC-signed, SSRF-guarded), job history, build log endpoint.
- **Build cache** keyed by backend, toolchains, resolved commit, effective flags, normalised profile, target and selection; one per user.
- **Firecracker sandbox.** Each build in its own microVM through the jailer, no network, own uid, cgroup limits, strict output extraction, fail-closed default. Systemd service for the server. Own guest kernel (Linux 6.18) and Debian 13 root filesystems (Rust and C/C++).
- **Rust backend** with vendored dependencies (fetch in a separate sandbox), `--offline --locked` builds, workspaces, binary selection, cross targets (x86_64 gnu/musl, i686, aarch64, armv7, armv6, wasm32) and PGO (instrument, upload, merge, optimize).
- **C and C++ backend** for CMake, autotools and Makefile projects on x86_64 and 32-bit x86, with `[c] cmake_args`, `SOURCE_DATE_EPOCH`, and `-ffp-contract=off` for reproducible numerics.
- **Default hardware rules** for projects without `koval.toml`, derived from the profile's CPU features.
- **Multi-user authentication.** Keycloak/OIDC resource server (ES384 only), roles `koval-read` / `koval-build` / `koval-admin`, per-user principals, service accounts, break-glass admin, and a Keycloak deployment with key rotation. Legacy API tokens keep working.
- **CLI** with human and agent modes: `--json` and NDJSON, stable exit codes and error codes, `koval schema`, `koval explain`, `koval login` / `logout`, `koval build`, `job wait`, `job download`.
- **Smart installer** (`/install/:project`, `/forge/install`) and prebuilt probes for x86_64, i686, aarch64 and armv6.
- **Security review** of December 2026: findings fixed with regression tests and mutation checks (`../archive/2026-12-17-security-review-2026-12/security-review-2026-12.md`).
- **SWARog in the build** (C/C++ and Rust, x86): host ISA scan of the returned binaries, rebuild with SWARog, CPUID-guard proofs (`plugins/swarog/docs/koval-integration.md`).
- **Provenance, first slice:** signed statements, transparency log, `koval verify` (`provenance.md`).
- **Dry run** (`POST /plan`, `koval plan`), **live build log** and **job cancel**, **time-travel test**, `[cache] defines`, and the first slice of the **panel** (`panel.md`).
- **Result:** llama.cpp built by Koval runs about 2x faster than the official release on an Ivy Bridge desktop, identical output; the gain is mostly from the newer compiler (`../archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md`).
- **SWARog stages 1 to 4** (separate tool, `plugins/swarog/README.md`): SIMD intrinsic lowering for AVX2/AVX, SSE4, BMI and crypto, verified against Intel SDE.

---

## Next

**Order of work** (2026-12-22). The sections below describe the items; this list is the order.

0. **Highest priority before `v0.1.0` (owner, 2026-12-24): [one API and equal plugins](#one-api-and-equal-plugins).** It starts
   when the repairs of December 2026 that change the same server files are done.
1. Before `v0.1.0`: the installer and the doctor; [popular projects](#popular-projects-build-as-they-are), items 1 to 4;
   C and C++ builds for 32-bit x86 (done, deployed 2026-12-23);
   [KOVAL Guard](#koval-guard-known-vulnerabilities) G1 and G2; the first [block](#build-images-from-blocks) (Meson); recipes and the suite of 20 projects.
2. Next to it, without holding up the release: [SWARog Runtime](#swarog-runtime) R2 and R3, [assembly](#assembly-automatic-replacement) A1,
   and [CACHEPARAMS](#cache-aware-builds-and-cacheparams) CP1 to CP3. (Plugins P1 moved to item 0.)
3. After `v0.1.0`: Guard G3 and G4; programs on an Eee PC; the first program on an Eee PC is a BitNet model, after the SSE3 and AVX replacements; Runtime R1, assembly A2, Runtime R7 (Key Locker, opt-in) and R4; plugins P2 to P4; the catalogue of
   blocks; the [panel](#panel) and the [installer creator](#installer-creator); CACHEPARAMS CP4 to CP7; the smaller sections below.
   The four packages of SWARog stage 5B (SSE3 to AVX, 512-bit integers, integer extensions, 512-bit
   floating point) are done (2026-12-23). Next in SWARog, before Guard G1 and G2 (owner, 2026-12-23): what is still missing in AVX and
   AVX-512 except FP16 (done with the packages mem512 and bf16; a few rare instructions such as AVX512ER are left), then
   Runtime R6 (AMX). Its per-thread memory is designed so that virtual memory for Emu64 can use it later.
   Faults of the server found in the audit are fixed beside it. No other large SWARog work starts before Guard.
   **Random programs every night** (owner, 2026-12-23): small generated programs that mix replaced instructions with
   ordinary code, compiled at several optimization levels and compared with the native result, beside the nightly SDE run.
   Tests of single instructions cannot see an error that appears only when the optimizer works on the code around them.
   Each failure prints its seed and becomes a permanent test. The generator of the second adversarial review is the start.
   Beside R6 since 2026-12-23, AMX is merged first: AVX512-FP16 (owner). It starts with a trial of multiplication in two ways, through 32-bit floats
   and in 16-bit integer lanes (twice as many per register), on a CPU without F16C; the faster exact way wins per target.
   Every operation with two operands is checked for all 2^32 pairs of inputs, in **two complete runs** whose checksums
   must agree, on two different machines where possible, so that a flipped bit in one run cannot pass as a result.
   A small experiment beside it: one replacement proved equal for every input
   ([building blocks](../ideas/swarog-building-blocks.md)).
   Every crash of a compiler in the test runs is now sorted by itself (`plugins/swarog/tools/crash-sort.py`): a bug of SWARog, a
   deliberate negative test, a refusal, or a possible LLVM bug.
   After Guard: a search for wrong results in rarely used instructions (XOP, FMA4, TBM, SSE4a), where a second emulator
   can stand in for the AMD processors that Intel's SDE does not know. It starts with a trial of half a day.
4. Only after a separate decision: Runtime R5 (virtual `CPUID`).
5. Beside all of this, as an experiment on its own branch that holds nothing up: [SWARog Emu64](../ideas/swarog-emu64.md),
   64-bit x86 code on a 32-bit CPU, from single operations to finished programs (owner, 2026-12-22).

### Popular projects build as they are

The first priority before the first release (2026-12-22). Goal: a widely used
C, C++ or Rust project builds without changes to its source, and where that is
impossible the error says why and what to do. A trial on 2026-12-21/22 failed for most
of the C and C++ projects tried, for a few shared reasons. In this order:

1. **Installer end to end**: the probe the server hands out and the server
   agree on the profile, tested with the very binary that is served, and
   `curl ... | sh` installs a real program in a test.
2. **Requests carry what upstream has no `koval.toml` for**: git submodules,
   `configure` options, the choice of the build system.
3. **Libraries are results too**, not only programs in `bin/`; a build log
   over the limit is cut, never a reason to reject the build.
4. **CPU-dispatched code** (zstd, whisper.cpp, xxHash): more guard proofs, and
   build options that leave out versions the target cannot run. The ISA scan
   is not relaxed to make a project pass.
5. **Missing tools**: build images from blocks (next section).
6. **Recipes** for known projects (for example the configuration name BLIS
   asks for), as reviewed data in this repository.
7. **Compatibility suite**: about 20 projects, built before every release; the
   result is published as a table, failures included.

**Gate for `v0.1.0`** (owner, 2026-12-22): the installer works, and at least 15
of the 20 projects of the suite build and pass their check, among them zstd,
llama.cpp, whisper.cpp and OpenBLAS.

Builds that need the network while compiling stay out of scope.

### KOVAL Guard: known vulnerabilities

Priority of the owner (2026-12-22). KOVAL compares the exact versions that go into a program with
public vulnerability databases, kept locally. Design: [ideas/koval-guard.md](../ideas/koval-guard.md).

- **G1:** the check before a build (`off`, `warn`, `deny`), with the findings in the panel, the CLI and
  the provenance. A project's own `koval.toml` can only make the policy stricter.
- **G2:** new advisories are compared with everything built earlier: alerts, a webhook, and a Guard
  screen in the panel with "Build again".
- **G2, the server itself** (owner, 2026-12-24): the same comparison for what KOVAL runs on, every 2 to 5
  hours at a random moment: Firecracker, the guest kernel, Rust, LLVM, git, Keycloak, its own crates and the packages
  of the guest images. An alert only for a known problem in a version in use; other new versions once a day in a
  summary. Nothing updates itself. A watch that has stopped is an alert too.
- **G2, who still has a key:** once a day the accounts, tokens, added computers and plugin publishers with
  the day of their last use; an administrator is asked to withdraw what nobody used for 90 days. And the backup: an alert
  when the last copy is too old or has never been restored as a test.
- **G3:** `swarog doctor` for finished files; the packages of the guest images.
- **G4:** help with updating a vulnerable dependency; a minimum age for new versions.

G1 and G2 come right after "Popular projects build as they are", items 1 to 4, and before the tools below.
It is not a promise that a program is safe: only published problems in identified components are found.

### Build images from blocks

A build environment put together from ready parts (2026-12-22): a common base
image and **blocks**, for example `meson`, `nasm` or a Fortran compiler. A
block is a prebuilt, read-only squashfs file attached to the build VM and laid
over the base with overlayfs, so choosing blocks builds no image and one block
serves many projects.

- `koval.toml`: `[image] blocks = ["meson", "nasm"]`, the same in a build
  request; detected from the project where that is certain (`meson.build`).
- Blocks and base come from one Debian snapshot, so their libraries match.
  Conflicting blocks are refused, not merged silently.
- The digest of every block is part of the cache key and the provenance;
  `koval plan` lists them.
- Only blocks from Koval's own catalogue at first, without user scripts.

Steps: (1) one block (meson, ninja, nasm), proven by a dav1d build; (2) a
catalogue of about ten with detection; (3) choosing blocks in the panel and
saving them as a set; (4) blocks from others, only after block files are signed
and checked.

### Provenance and signatures

Implement `provenance.md`: in-toto/SLSA attestations per artifact, SHA-384/512 digests, a composite post-quantum signature (ML-DSA-87 plus SLH-DSA-SHA2-256s), `GET /keys`, `koval verify`, input trust levels recorded per artifact, signed guest images. Then a cryptographic bill of materials. Inventory: `crypto-inventory.md`.

Status (merged into dev 2026-12-19; deployed 2026-12-21, commit 80aa32d): first slice done: a signed in-toto/SLSA v1 statement per finished build (canonical JSON), SHA-384/512 artifact digests, ML-DSA-87 and SLH-DSA-SHA2-256s signatures (both required), keys from `server admin provenance-keys`, `GET /keys`, `GET /build/{id}/provenance`, the own Merkle log (SHA-512, inclusion proofs, signed checkpoints), `koval verify`. Still open: consistency proofs, input trust levels in the statement, signed guest images, the CBOM (`provenance.md`, "Deferred").

### Build identity note in binaries (`.note.koval`)

A documented ELF note section in every binary Koval builds, so that a binary
found anywhere (production, a customer, a leak) can be traced to the build
that produced it with `koval verify` or `swarog doctor`. Design rules:

- **Open, not hidden.** Anything in a binary is visible to `readelf`,
  `objdump` or `strings`; the note is described in Koval's public
  documentation and read by `koval verify`. An organisation that uses it
  tells its developers through its own policy.
- **Deterministic.** The build identifier is derived from the build's inputs
  (a digest of the cache key), never random, so two builds of the same inputs
  stay byte-identical and the cache and the rebuild-and-compare check keep
  working.
- **Signed.** The note carries a digest that links it to the build's signed
  provenance record (post-quantum signatures, see "Provenance and
  signatures"); an unsigned identifier could be copied or forged.
- **No personal data by default.**

Fields (each one optional):

| field | content |
|---|---|
| `build_id` | digest derived from the cache key |
| `instance` | identifier of the Koval instance that built it |
| `provenance` | digest/URI of the signed provenance record |
| `org.*` | organisation fields set by the instance administrator (project, cost centre, policy level, ...) |
| `requester` | the Keycloak subject that requested the build (personal data: off by default) |
| `recipient` | per-recipient mark for leak tracing (see below) |

**Policy per field, set by the instance administrator.** For every field
separately the administrator chooses one of:

- `forced`: always written, the requester cannot turn it off;
- `forbidden`: never written, the requester cannot turn it on;
- `requester`: the requester decides per build (in `koval.toml` or the build
  request), with a **default per Keycloak role** (for example
  `koval-build` → off, `koval-admin` → on), so different roles get different
  defaults.

The effective choice of every field is part of the build request, so it is
part of the cache key and is recorded in the provenance; `koval plan` shows
it before the build.

**Per-recipient marking** (`recipient`): a different, signed mark per
customer or recipient, to trace leaks. Only as a deliberate organisation
policy; binaries for different recipients then differ by design, which the
provenance records.

### Observability and agent workflow

- **Done and deployed (2026-12-22): plan endpoint** (`POST /plan`, `koval plan`): flags with their origin, backend, SWARog mode, guest image and cache status of a build without running it (see [api.md](api.md)). The panel does not use it yet.
- **Done (2026-12-20): SSE stream of build logs** (`GET /build/{id}/log/stream`,
  `koval job log --follow`). Live lines come from the build VM's serial port,
  rate-limited in the guest (about 32 KiB/s); the stored log stays the
  reference. Needs the `koval-jail` of 2026-12-20 or later (it passes the
  console through). Deployed and checked through the jailer (2026-12-22).
- **Done (2026-12-20): job cancellation** (`POST /build/{id}/cancel`,
  `koval job cancel`, status `cancelled`, exit 14, `KV-C0002` for finished
  jobs). Deployed; cancelling a running VM checked through the jailer
  (2026-12-22).
- Open: the fetch and vendoring phases have no live output; the live view
  of a chatty build is partial.

### Panel

A per-user OxiUI panel as a separate App Server process, authenticated through the Keycloak device flow, with live logs. Rules for the App Server are in `auth-keycloak.md`.

**First slice done (2026-12-19, merged):** `koval-panel` (`docs/panel.md`): login (device flow or API token), the build list, one build with its live log, cancel. Next: start a build, choose image blocks, personas, more admin screens (API tokens has one), then the log through OxiUI's list operations (U.PatchOps).

**One panel only** (owner, 2026-12-22). The web page at `/` and `/ui`, older than the OxiUI panel, was removed on 2026-12-23.
Webhooks (add, list, delete) and API tokens (create, revoke, restore; administrators) are in the command line and in the
panel.

**The panel and the CLI grow with the project** (owner, 2026-12-22). A new feature is finished only when its place is settled in all three: the panel, the CLI for people, and the CLI for agents (`--json`):

The names (owner, 2026-12-22):

| Name | For | What it is |
|---|---|---|
| **GUI** | people | the panel, one OxiUI page with two appearances: graphical in a browser or a window, and in a terminal over SSH |
| **CLI** | people | `koval ...`: type a command, read a short answer |
| **CLI for agents** | AI agents, CI, scripts | the same commands with `--json`: stable fields and exit codes, never a question |

The GUI in a terminal is still the GUI (screens, buttons, focus), not a CLI. A design shows both appearances of the GUI.

1. Before the work: who needs to see or decide something here, when, and what they do next. The result is a short design: screens, every state (empty, loading, error, no permission, old data), the texts, and how it looks in an 80x24 terminal and in a browser.
2. The panel change is merged with the feature, or directly after it as a named step.
3. A feature that needs no panel change says so, with the reason, in its merge.
4. The screen is tried with the real server before the merge: by keyboard alone and by mouse alone, in a terminal and in a browser, and by touch on a phone.
5. The CLI gets the same function in the same merge. For people: a short answer first, then what to do next. For agents: the same facts with `--json`, stable field names, documented exit codes and error codes, never a question that waits for an answer, and the command in `koval schema`. Both come from the same typed data (`koval-client`), and tests cover both.

Features that already exist without a panel are caught up in this order: KOVAL Guard, starting a build with its options and the dry run (`koval plan`), libraries and files of a result, provenance (`koval verify`), SWARog's report and the time-travel results of a build.

### Installer creator

Owner, 2026-12-22. A form in the panel, and `koval installer create` (with `--json`), that makes an
installer for a project: name, icon, description, licence text, project and version. The user gets one
command or one file that measures the machine and installs the program built for it. After KOVAL Guard
and after builds can be started from the panel; Linux first, Windows only when KOVAL builds for Windows.

- It is free and under the MIT licence like everything else. Installers show a small "Built with KOVAL"
  mark by default, and the mark can be switched off. No licence condition enforces it.
- The name and the logo of KOVAL are not covered by the code licence: an installer must not look as if the
  KOVAL project published the program.
- A created installer shows who made it and from which source, and `koval verify` can check what it
  installs when the server signs its builds.

### Keycloak in production

Run the deployment against a real realm with Google login configured by the operator, a public hostname with TLS, and an opt-in integration test against a disposable Keycloak.

### Cache-aware builds and CACHEPARAMS

**Done and deployed (2026-12-22):** structured `cpu.caches` in the profile (sysfs, CPUID fallback); opt-in `[cache] defines = true` gives
the `CACHEPARAMS_*` values to C, C++ and Rust; GCC gets `--param` for the L1 and L2 sizes (never clang). See `docs/koval-toml.md`.

**CACHEPARAMS becomes one solution of three parts** (owner, 2026-12-22): the values, ready loops, and measurement on the target. The aim: an author
does not adapt a program to hundreds of processors and disks and keeps no tables of them in the code. The probe measures, the library computes a
good plan at build time, and the program corrects it while it works, for the whole path from the disk to L1. Specification:
[Draft 2](../cacheparams/SPEC.md). Each stage has its own tests and its own merge:

| Stage | Content | Finished when |
|---|---|---|
| **CP1** | Draft 2 of the specification | done (2026-12-22) |
| **CP2** | loops `blocks` and `partitions` in C, C++ and Rust | the same results for all piece sizes, odd ones too; three example programs |
| **CP3** | tuning while the program works, cold and warm start | the limits of section 13 of the specification hold on an Eee PC, an i5-3450 and an EPYC server |
| **CP4** | `probe --calibrate`: piece sizes per kind of job and the bandwidth of every level, for one core and all cores; the estimate of section 12; KOVAL passes the plan to a build and shows it in `koval plan`, in `--json` and in the panel | a build without any setting starts with the measured value; the limiting level is predicted before measuring, for three jobs on three machines |
| **CP5** | loops `tiles` and `passes` | as CP2 and CP3 |
| **CP6** | loop `stream` for data larger than RAM | reading and working overlap; compared with a plain read loop on an SSD and on a hard disk |
| **CP7** | packed data (8 to 16 bits per number) in the same loops, first test on sparse matrices | at least 1.1 times faster in a real program, never a wrong result |

Measured so far: work in pieces of 32 KB made three ordinary jobs 1.1 to 12 times faster on a Celeron M, 2 to 11 times on an i5-3450 (up to 34
times with four copies at once) and 1.5 to 4 times on an EPYC server. Values taken from the measured cache sizes were **not** better
than a fixed 32 KB there, because all three CPUs have a 32 KB L1. For a matrix product with good defaults, fitted sizes brought nothing on the Celeron M.
That is why the measurement (CP3, CP4) has to prove its worth, and a CPU with another L1 size is still missing.

**How long the probe measures** (owner, 2026-12-22) is a choice with a hard limit of five minutes (CP4):

| Level | Time, about | Content |
|---|---|---|
| `quick` (default) | a few seconds | what the probe measures today |
| `standard` | 30 seconds | also the bandwidth of every level, one core and all cores, and the best piece per kind of job |
| `full` | at most 5 minutes | more rounds and sizes, disk reads of several sizes, the spread of every value |

- **Installer:** the author of an installer can fix the level (in the address, in `koval.toml`, later in the installer creator). If the author does not,
  the user is asked, with the expected time next to each choice. Without a terminal nobody is asked and `quick` is used.
- **The user has the last word:** `KOVAL_PROBE_LEVEL` overrides both, because it is the user's machine. Ctrl+C ends the measuring and continues with `quick`.
- **Command line:** `probe --level quick|standard|full`, with the remaining time on stderr and only JSON on stdout.
- A result is kept on the machine and used again by later installations until the CPU, the RAM or the level asked for changes, so five minutes are paid once.
- A level is offered only when a build uses its values; until CP3 and CP4 work, longer measuring would bring nothing.

Reused with credit, permissive licences only: the block-size model of BLIS, ideas from ATLAS, OpenTuner, Pluto and the published method of latency
based tiling. No code from GPL projects such as FFTW.

Later: `koval.toml` rules on cache sizes, BOLT for code layout, and profiles sampled on the target machine that feed PGO and BOLT.

### SWARog integration

Exceptions (`[[swarog.exception]]`, 2026-12-18): named, reasoned, expiring exceptions to the host ISA scan. Since 2026-12-22 (deployed 2026-12-23) the scan accepts CPUID guards that `swarog doctor` level 2 proves, and the key is **deprecated**: it stays only for what cannot be proven (dispatch tables, flags in heap objects or exported variables, resolvers that ask another module, 32-bit code). Proofs through ifunc resolvers and `target_clones` are accepted too (deployed 2026-12-23). The key can be removed when the rest has another answer.

Apply SWARog between the fetch and build phases when a project's intrinsics exceed the target's ISA: detect, lower, check with the ISA scanners, record in the provenance. In this order (2026-12-18):

1. **Done (2026-12-18): port the plugin to LLVM 19 and 23 first**, the versions in Koval's guest images (clang 19 in the C/C++ image, LLVM 23 in Rust 1.100.1), with the full test suite on each. A pass plugin must match the compiler's LLVM version, so this is the real blocker.
2. **Done and deployed (2026-12-18): C/C++ integration** through `clang -fpass-plugin` in the C/C++ guest image, with what was lowered recorded in the build's provenance. This is enough for the acceptance test (Microsoft's bitnet.cpp, C++) to run through Koval. Design and status: `plugins/swarog/docs/koval-integration.md`.
3. **Done (2026-12-19): shared rule core.** SWARog's rules are
   `.automagicon` files (`plugins/swarog/rules/`, format and checks in
   `plugins/swarog/docs/rules.md`), compiled into the plugin; the tables in the C++
   code are gone. Only the `ir` layer exists; signing and the per-rule
   provenance record follow on the same format.
4. **Rust integration** (route decided 2026-12-18). The "now" part is
   **implemented (2026-12-19) and deployed**, with a Rust guest image that
   carries the plugin. Design, limits and results: `plugins/swarog/docs/koval-integration.md`,
   section 8.
   - **Now (implemented):** a `RUSTC_WRAPPER` adds `-Z llvm-plugins` with the SWARog plugin
     only to codegen units for `--target` crates (never build scripts or
     proc-macros), with `RUSTC_BOOTSTRAP=<crate name>` scoped per crate and
     `-Z allow-features=` so no unstable language feature is enabled; never a
     global `RUSTC_BOOTSTRAP=1`. The plugin is built against the exact LLVM
     commit of the image's rustc, with a smoke test in the image build.
     Incremental compilation is off for SWARog builds (the plugin's settings
     are not part of rustc's incremental hash). Measured on Rust 1.100.1:
     real crates (regex, memchr, sha2, ...) byte-identical results, no
     instruction outside the target, reproducible.
   - **Target:** a rustc built in the image against the image's own LLVM 23
     shared library with a small patch that loads the plugin directly: no
     `RUSTC_BOOTSTRAP`, no ABI risk.
   - **Not now:** linker-plugin LTO (`ld.lld --load-pass-plugin`): today the
     plugin loads but lowers nothing there (it registers only at pipeline
     start), and running at link time it would see optimised IR the tests do
     not cover. Revisit after SWARog gains an LTO registration with tests.
   - Open item: code behind `is_x86_feature_detected!` and `xgetbv` checks
     (RustCrypto `cpufeatures`): the scan accepts it when the guard is proven;
     an intrinsic the pass cannot lower still fails a SWARog build.
5. **Helper library and support matrix** (2026-12-18), built on the rule core: each helper is an implementation that a rule names, and the matrix is generated from the rule files. **Matrix done, helper mechanism done (2026-12-19):** `plugins/swarog/docs/support-matrix.md`, `plugins/swarog/docs/helpers.md`; the first helper is the integer FMA. Next: helpers for the hard work packages.
6. **Afterwards**, not blocking integration: the remaining LLVM versions (16 to 18, 20 to 22), the module split, and stage 5. Ivy Bridge class targets are already covered by stages 1 to 4.
   **Stage 5 is the full x86 compatibility matrix** (owner, 2026-12-21): every x86 instruction set
   extension from XED's tables (Apache-2.0), grouped by generation and CPU model; a generator that
   writes one test program per intrinsic with edge-case inputs by type (C first, Rust through
   `core::arch` later); the native result under Intel SDE for every generation up to AVX-512, AMX and
   AVX10, compared bit for bit with the lowered program on every rung, with the Eee PC (Pentium M, no
   SSE3) as the real-hardware floor; AVX-512 family by family, masked forms described once in the rule
   core. Instructions the compiler emits from generic IR are LLVM's own legalisation; inline assembly
   and `.S` files are out of the pass's reach (see Assembly and Binary insight). Speed is secondary: the goal is the principle
   "runs everywhere, bit for bit".
   **5A** is the matrix and the test generator (2026-12-22): `plugins/swarog/docs/stage5-matrix.md` (generated) and
   `plugins/swarog/docs/stage5-generator.md`. **5B** (2026-12-23) fixed what it found and added the lowerings of four
   packages; two more followed (gather, scatter and embedded rounding; BF16 with AVX-NE-CONVERT), see
   `plugins/swarog/docs/stage5b-*.md`. FP16 arithmetic, AMX and a few smaller sets are still refused.


Verification additions (2026-12-18):

- **Formal proofs with Alive2** (translation validation, MIT/Apache-2.0
  WITH LLVM-exception): for lowering rules whose source intrinsic Alive2
  models (58 of the 190 table entries on LLVM 18), prove the lowering
  equivalent for all inputs, in addition to the SDE equivalence tests on
  sampled inputs. A column in the support matrix.
- **Debug-info preservation**: run LLVM's `debugify` checks after
  `swarog-lower`, so lowered code keeps correct source locations (needed by
  `swarog doctor` and the unified graph).

### SWARog Ext: verified rewrite rules (`.automagicon`)

Decision (2026-12-18, names and order 2026-12-19): part of the free MIT core.

- **SWARog** keeps its present meaning: instructions and intrinsics the
  target CPU lacks, lowered in LLVM IR to bit-exact equivalents (including
  SWARog Runtime).
- **SWARog Ext** is every other replacement of "implementation X, wherever
  it is used, by Y": source code, linked symbols, build flags.
- **Both use one rule core**: the same rule file format (`.automagicon`,
  versioned JSON), checks, signing and provenance. SWARog is the first user
  of the core, not a separate system that is adapted to it later.

A rule names what it matches, when it may apply, the replacement, the layer
and the oracle. The format is ours; patterns are not a new language, each
layer reuses an existing engine.

- **Layers**: LLVM IR (SWARog), link (symbol substitution such as `--wrap`),
  build flags, source (ast-grep).
- **Every rewriting rule carries an oracle** matched to its layer: SDE or
  Alive2 for IR, a differential run of X against Y in the Firecracker
  sandbox for symbol substitution, `abidiff` for ABI-changing flags. A rule
  without an oracle may only detect and report, never rewrite.
- **Provenance**: the build record lists each applied rule, every site it
  changed and the evidence that checked it.
- **Signing**: rule files are signed with ML-DSA-87 and SLH-DSA, per the
  post-quantum policy.
- **Known limit of the link layer**: `--wrap` redirects only undefined
  references, so calls inside the same object file or inside an already
  linked shared library keep using X; the rule must detect and report
  these sites.

Stages:

1. **Rule core** (SWARog integration step 3). The hard-coded tables in
   `SWARogLower.cpp` (which intrinsic, which CPU feature, hard error or
   opt-in, which lowering) become `.automagicon` files, compiled into the
   plugin at build time. The lowering code itself stays C++ (later also
   bitcode helpers); a rule refers to it by name, because algorithms such as
   the FMA emulation are code, not patterns. The old tables are removed in
   the same change, with no compatibility path. Accepted when the plugin
   produces identical IR before and after on the whole test corpus and the
   full test suite passes on LLVM 18, 19 and 23. Signing and the
   per-rule provenance record follow on the same format.
2. **Link layer** with the differential sandbox test: the first SWARog Ext
   rules. **Done and deployed (merged 2026-12-21):** link
   rules in the same format and tool (`plugins/swarog/docs/rules.md`, "Layer link"),
   `[swarog_ext] link` in `koval.toml` (C/C++, opt-in), `--wrap` with the
   replacement built in the VM, the oracle (driver kind `cmp3`) run in the
   build VM before the project's code and judged by the server against its
   own reference, the server's disassembly of every returned binary
   (redirected and not redirected sites, the replacement compared with the
   oracle's driver, both from the build VM), the record in `build_metadata.swarog_ext` and provenance. Rules:
   `ct-memcmp` (replace) and `audit-unbounded-copy` (detect). Open: signing
   of rule files (with the ir rules), `--defsym` (reserved), project-supplied
   rules (needed for item 6 of "Binary insight"), an oracle run in a VM of its
   own so that its result is not a claim of the VM that ran the build.
   Decisions on the link layer (owner, 2026-12-21): the oracle stays in the
   build VM for KOVAL's own rules, a separate oracle VM comes with rules from
   others; a failing oracle stops the job before the build; rules supplied by
   projects only after rule files are signed; Makefile projects also get
   `make LDFLAGS=...` on the command line, as `CC` already is; new driver kinds
   only for a concrete case (first candidate: the BitNet hot kernel). The early
   stop and the `LDFLAGS` delivery are implemented and deployed (2026-12-22).
3. Build-flag rules with `abidiff` (this is where Y2038 `-D_TIME_BITS=64`
   belongs, together with the time-travel test), then ast-grep source rules,
   then Alive2 proofs, then an LLM that only proposes rules for review.

### SWARog Runtime

Each stage is a separate piece of work with its own tests and merge (owner,
2026-12-22). The order follows the dependencies, not the numbers:

1. **R2** done and deployed (2026-12-22, `plugins/swarog/docs/runtime.md`).
2. **R3** after R2: small, and it needs no state.
3. **R1** after stage 5A and before the AVX-512 families (5B), because many
   AVX-512 forms carry their own rounding mode.
4. **R4** after R1 and the AVX-512 families, because it also needs state shared by the whole program and is only an opt-in.
5. **R6** (AMX tiles) after the VNNI lowerings of stage 5B, whose dot products it uses; moved before Guard (owner, 2026-12-23), after a study of the design and its speed.
6. **R7** (Key Locker without its protection, only on request) after R6 (owner, 2026-12-22).
7. **R5** (virtual `CPUID`) last, and only after a separate decision.

A small runtime linked into the
program, as LLVM bitcode like the helper library (one build per LLVM major,
`no_std` core, no panics, no allocation), that holds state the processor
would hold and calls the operating system where the processor would ask the
hardware. It turns several of today's hard errors and opt-ins into faithful
lowerings. Rule: a runtime lowering is the default only when it keeps the
instruction's documented contract; anything weaker stays an explicit opt-in
with a warning. Programs built freestanding (no operating system) keep
today's behaviour, because the runtime needs the OS.

**Stage R1: shadow processor state**

- A per-thread shadow of MXCSR (rounding mode, DAZ, FTZ, exception flags) in
  thread-local storage. Lowered floating-point operations read the rounding
  mode and DAZ/FTZ from it and set its exception flags; lowered
  `ldmxcsr`/`stmxcsr` update both the real MXCSR and the shadow bits the CPU
  lacks.
- Possible: correct `vcvtps2ph`, rounding and conversion lowerings under
  non-default rounding modes; DAZ on CPUs without it, for lowered operations.
- Limits: the shadow is seen only by operations SWARog lowered. Ordinary
  floating-point code the compiler emitted itself does not see it; full
  consistency would require lowering all floating-point arithmetic, which is
  too slow. A program that changes MXCSR bits the CPU lacks gets a build
  warning. Flags such as CF/ZF need no runtime (they are plain IR values).

**Stage R2: operating-system services instead of hardware sources (done 2026-12-22)**

- `RDRAND`/`RDSEED` → `getrandom()` (the instruction's contract is "a
  cryptographically secure random value or a failure flag", which the
  kernel's generator meets; failure maps to the flag). `RDRAND` by default
  instead of the current hard error; `RDSEED` as an opt-in, because its "raw
  entropy" contract is stronger than what `getrandom()` promises.
- `RDTSCP` → `lfence; rdtsc` plus the processor and node number from
  `getcpu()` (Linux stores `node << 12 | cpu` in `IA32_TSC_AUX`, which
  `RDTSCP` returns). Replaces today's opt-in that returns processor 0.
  `RDPID` returns the same value and is lowered the same way.
- Limits: needs Linux (or another OS with these calls); one system call per
  instruction is slower than the instruction, and it lengthens the time a
  program measures with `RDTSCP`.

**Stage R3: memory ordering and cache control**

- Fences: `mfence`/`lfence`/`sfence` on CPUs without SSE2 → a locked no-op
  read-modify-write on the stack (`lock or [esp], 0`), which is a full
  barrier. Exact.
- `CLWB`/`CLFLUSHOPT` → `CLFLUSH`: a stronger, correct guarantee, only
  slower. Default instead of today's `clflush-nop` opt-in. A target without
  `CLFLUSH` keeps the opt-in, because there the instruction would be dropped.
- Limits: persistence ordering on non-volatile memory follows the stronger
  instruction's rules; performance differs.

**Stage R4: atomic operations the CPU lacks (opt-in only)**

- `CMPXCHG16B` on early x86-64 CPUs (and wider atomics generally) → a
  runtime lock table keyed by address.
- Limits, why it stays opt-in: correct only between threads of this program
  that all go through the runtime; not against another process or a device
  sharing the memory; the operation is no longer lock-free, which matters in
  signal handlers and for real-time code.
- `RTM` keeps today's behaviour (every transaction aborts, which the
  documentation allows and every correct program handles).

**Stage R5: virtual `CPUID` (opt-in only, needs a separate decision)**

- Reports features that SWARog lowers, so a program picks its faster path (for
  example AVX2) that SWARog then lowers.
- Condition: a feature may be reported only when every use of it in the whole
  program, with its libraries and assembly, was lowered; the scan of the
  finished binary has to prove it. Otherwise the program crashes or, as with
  `lzcnt` on older CPUs, silently computes something else.
- Limits: this changes what the program believes about the hardware, so it is
  never the default, and the lowered fast path is not always the faster one.

**Stage R6: AMX tiles**

- The eight tiles (1 KB each) and their configuration live in memory of the
  thread; loading, storing, zeroing and releasing a tile work on that memory.
  The multiplications become the dot products of stage 5B (INT8 first, then
  BF16, FP16 and the newer forms).
- Goal: programs that need AMX run on older CPUs with the same results. It is
  not a speed-up: real AMX has a multiplier of its own.
- A program first asks Linux for permission to use the tiles (`arch_prctl`),
  and a CPU without AMX refuses. How the runtime answers is part of the design
  and must be visible to the user, because programs with a runtime check
  (llama.cpp, oneDNN) otherwise choose another path by themselves, which is
  often the faster one.
- Until then the refusal message should say "not written yet" and not, as
  today, that no software equivalent exists.
- Tests: tile operations compared under Intel SDE (Sapphire Rapids), tile
  shapes with partial rows and columns, several threads, and a real program.

**Stage R7: Key Locker without its protection (opt-in only)**

- Key Locker lets a program hand an AES key to the processor and keep only a
  handle. The runtime can give the same encryption results, but the key then
  lies in ordinary memory: **it works, it does not protect**. Meant for tests
  and for running a program at all, not for guarding secrets.
- Never the default. The opt-in key says so in its name (`keylocker-insecure`),
  and the warning appears everywhere: in the build log, in `koval plan`, in the
  panel, in the signed description of the result and on standard error when the
  program starts. The support tables say "on request, no protection", never "works".
- Handles from real hardware do not work with the runtime, nor the other way
  round. The AES itself uses the constant-time lowering.
- Not for SGX, TDX, SEV and other technologies that prove to somebody else that
  a program runs protected: an imitated proof would be a deception.

**Never in the runtime**

- Privileged and system instructions (page tables, interrupts, MSRs): they
  fault in user programs anyway; out of scope.
- Timing properties: constant time must come from how a lowering is written
  (as with bit-sliced AES), not from a runtime.

**Tests for every stage:** the SWARog harness (equivalence against native
code under Intel SDE on every rung and LLVM version, mutation checks, ISA
scans), plus per stage: R1 rounding-mode and DAZ/FTZ matrices; R2
statistical sanity of `getrandom` results and correct failure flags, CPU
number checks under `taskset`; R3 litmus tests for ordering; R4 stress tests
with many threads.

### Assembly: automatic replacement

The pass sees LLVM IR, so inline assembly and `.S` files are out of its reach
today. Part of the work can be automated (owner, 2026-12-22), in separate
stages. In every stage the replacement is one that SWARog already tests
against the real instruction, and the scan of the finished binary checks that
nothing was left.

- **Stage A1, inline assembly in C, C++ and Rust** (after Runtime R3; starts as
  a trial): blocks made only of instructions from an allow-list (for example
  `lzcnt`, `shlx`, `pdep`) become the matching intrinsic or plain IR, and
  SWARog lowers that. The block itself names its operands and the registers it
  changes. A block with anything else stays as it is and is reported.
  Every block appears in the report and in `--json` (owner, 2026-12-24):
  replaced (by what, and which test proves it), refused (why), or in need of a
  proposal. A person or an AI agent may write the proposal; the comparison with
  the real instruction decides, never the author of the proposal.
- **Stage A2, `.S` files** (after Runtime R1): LLVM's assembler parser reads
  the file; each instruction the target lacks is replaced by code that saves
  the registers and flags in use, calls a function with the lowered
  instruction, and restores them. The rest of the file is not interpreted.
- **Hot loops** stay with "Binary insight", item 7: a person or an AI agent
  proposes a version, and the comparison with the original decides.

Limits: A2 can be very slow inside a loop, slower than the project's plain C
version. Registers the CPU does not have (`ymm` without AVX, `zmm` and masks
without AVX-512) have to live in memory, which needs the per-thread state of
Runtime R1. Code for cryptography also needs the constant-time check. The red
zone, unwind information, macros and self-modifying code need their own rules
or a refusal. Lifting whole programs from assembly back to IR is not planned.

### One API and equal plugins

Planned (owner, 2026-12-24); not built yet. Today Rust and C/C++ are built into the server, the doctor is linked into it,
the three roles are fixed names in the code, and the panel has only screens written by hand.

- **A small core** holds what everybody must trust: queue, sandbox, cache, signatures, users and permissions. Security
  does not depend on a plugin.
- **All plugins are equal.** Rust, C/C++, SWARog and the doctor go the same way as any other plugin. Adding one needs
  authorization; plugins are added, changed and removed through the API and its GUI. That a server needs, for example,
  a scanner is a setting of its administrator, not a privilege of a plugin.
- **A plugin may bring its own API** under KOVAL's address. The core checks who asks and what they may do; the plugin
  never gets the user's token.
- **The identity provider is special.** No plugin can take its place. A JSON file maps its roles to KOVAL's roles, and
  KOVAL's permissions become finer than three roles.
- **A plugin lists every server outside this KOVAL that it sends to**, and the core enforces the list.
- **The API carries what is functional, not a shape:** which things exist, what can be asked and what can be done. Every
  user interface makes its own shape of it: the panel in OxiUI, any other GUI, `koval` for people, and `koval --json`
  for agents and scripts.
- **Every plugin brings its documentation and texts**, in English and, if possible, in a second language.

Steps: (1) each language describes itself and the question "is it C?" goes (P1 below); (2) role mapping, finer
permissions and a machine-readable description of the API; (3) one manifest for every plugin, with adding and removing;
(4) APIs of plugins and the enforced list of servers; (5) the guide for authors with a working example; (6) after
`v0.1.0`: screens drawn from the functional descriptions, in the panel and in `koval`. The descriptions themselves are
part of the format from the first day. Documents that describe the architecture change with the code, not
before it.

### Plugins: what is one and what is not

Checked against the decision of 2026-12-16 ("Koval is a layer, a language is a plugin") on 2026-12-22:

| Part | State |
|---|---|
| SWARog | a real plugin: a file the compiler loads, one per LLVM major |
| Rules (`.automagicon`) and blocks of a build image | data and tools, not plugins |
| Rust, C and C++ | behind one interface, but built into the server; the core still asks "is it C?" in several places and takes everything else for Rust |
| Zig, Linux kernel, OxiScript, Go | planned as plugins |
| Queue, sandbox, cache, signatures, KOVAL Guard | core, and they stay there: security must not depend on a plugin |

Order (owner, 2026-12-22):

- **P1, step 1 of [one API and equal plugins](#one-api-and-equal-plugins), before `v0.1.0` (planned on 2026-12-22 for the time right after the compatibility pack, not started then):** the question "is it C?" is replaced by a description that each language gives of itself: image, kind of flags, how
  dependencies are fetched, SWARog mode, how cache values are passed. Rust and C first, with the same results and, for one fixed server identity, the same cache keys as before.
- **P2:** the Linux kernel plugin (below), first without a kernel mode of SWARog.
- **P3:** kernel mode in SWARog, after assembly A1 and A2, because most of these instructions are in assembly. Newer system instructions get older
  equivalents where the manuals allow it. Protection (SMEP, SMAP, CET), virtualisation and enclaves are never imitated. **Only the kernel plugin can switch
  this mode on, never a project.** The kernel already adapts itself to the CPU at start, so the gain is mostly in modules from outside.
- **P4:** plugins as separate programs (`plugins.md`), when the first one from outside the server is ready, for example OxiScript.

### Languages: Zig and a Linux kernel plugin

- **Zig** (`build.zig`): profile → `-Dcpu=`/`-Dtarget=` (including i686),
  `ReleaseFast`/`ReleaseSafe`; toolchain from ziglang.org with a verified
  signature; PGO only if LLVM instrumentation works through Zig, otherwise a
  documented limitation.
- **Linux kernel** as its own plugin (Kbuild/Kconfig): pinned kernel.org
  sources with a verified signature, profile → CPU and cache options of that
  kernel version, clang `LLVM=1` with optional ThinLTO, AutoFDO/Propeller
  described; boot test in QEMU (x86_64 and i386) to a console line; output
  with provenance. Installing on real hardware only with the owner's consent.

### Trusted build server (SLSA)

- **Allow-list of sources:** clone only from listed repositories, optional
  requirement of signed commits.
- **Provenance and `koval verify`** (see "Provenance and signatures" above).
- **Authorization by compiled result (research, prototype):** decide who must
  approve a change by which compiled units changed (crate, object file, LLVM
  bitcode before LTO), not by which files changed, so a change in an allowed
  file that alters a protected module through a macro, header or generic is
  caught. It uses the same per-compile-unit shards as the build diffs of the
  binary insight track.
- **Research notes:** reproducible builds as a tampering detector (two clean
  builds must match), confidential VMs (SEV-SNP/TDX), memory tagging
  (MTE/CHERI), taint tracking.


Additions (2026-12-18), ideas going back to the 1980s–2000s that were
limited by tooling or compute then:

- **Dependencies actually read by the build** (after DEC SRC's Vesta and
  Apollo's DSEE): record every file the build reads inside the microVM
  (e.g. fanotify), store it in the provenance; enables exact rebuild
  decisions and detection of builds that read what they should not (for
  example test data).
- **Signal "code in the binary without source in the commit"**: a function
  present in the produced binary that maps to no source in the commit (the
  xz-utils 2024 backdoor pattern) is flagged for review.
- **Mechanical anomaly signals against the project's own history**: new
  IFUNC resolvers or constructors, a build that reads `tests/`, changed
  fetch results for the same lockfile, an unusual graph shape in an
  unchanged module; flags for human review, never automatic verdicts.
- **Diverse Double-Compiling** (Wheeler 2005/2009) for the guest compilers
  (gcc, clang), against a compiler built reproducibly by Koval itself, as a
  defence against Thompson's "trusting trust" attack.

### Tests on real hardware

For every language: a sample project built by Koval for the profile of the
owner's desktop and of a 32-bit netbook (Pentium M class), run there, with
timing against a build without Koval (median of several runs).

First result (2026-12-20): SWARog's 84 test programs for Pentium M (LLVM 18, 19,
23) give on the netbook the same output as the native instructions under SDE
(`plugins/swarog/docs/real-hardware.md`). Timing and Koval-built sample projects are
still open.

### Time-travel test

MVP (2026-12-19): `[time_travel]` in `koval.toml` runs a returned program in
the build VM at the real time and with the VM clock set to chosen instants
(Y2038 presets or any time from 2000 to 2199); a failure only at an instant is
`KV-B0007` (`koval-toml.md`).

Later: **Y2038 ABI check.** Rebuild with `-D_TIME_BITS=64
-D_FILE_OFFSET_BITS=64` (matters for 32-bit glibc targets), compare the
library ABI before and after (in the style of abidiff) and flag libraries that
need a soname bump; also warn where a `time_t` is truncated to `int`.

### Binary insight for people and agents

What only a build server sees: which instructions each compiled function
uses, what SWARog lowered, and what a target machine cannot run. General
source navigation is left to existing tools (clangd, rust-analyzer, SCIP).
Design: `ideas/swarog-doctor.md` and `ideas/code-graph.md`. In this order:

1. **`swarog doctor --json`**: find instructions a target CPU cannot run in a
   binary and its whole library closure, after a crash, or in source/IR;
   locate them (function, file, line), classify them with SWARog's table,
   mark each site `guarded` / `unguarded` / `unknown` (CPUID dispatch), and
   advise as data. Confirmation by a run under Intel SDE. **This item
   retires the `[[swarog.exception]]` stopgap**: the host scan can then pass
   a `guarded` site itself, and the exceptions (each with an `until` naming
   this item) should be removed. Also as
   `koval doctor <binary>` with the machine's hardware profile as target.
   Status: MVP merged into dev (2026-12-19): binaries and their library
   closure, rule classes, guard detection level 1 (ifunc only), JSON schema 1
   (`docs/swarog-doctor.md`). Guard detection level 2 (CPUID tests proven by
   data flow, x86-64) merged into dev (8d3ea62, deployed 2026-12-23). The host scan
   accepts level-2 proofs (2026-12-22, deployed 2026-12-23). Soundness pass
   before the first release of the Action (2026-12-22, merged, deployed
   2026-12-23): ifunc resolvers proven for what they test (level
   1 removed), the server accepts that proof, files that cannot be read in
   full are `not analysed` (exit 3; the server's scan fails), JSON schema 2.
   Not yet: core files, source/IR, the SDE run, `koval doctor`.
   First step of item 8: the GitHub Action `action/doctor` (composite, `min-cpu`
   and `fail-on`, job summary) is merged into dev, not released; its workflow
   `.github/workflows/doctor-action.yml` runs on GitHub and passes.
2. **Function graph per build** for C, C++ and Rust, from LLVM IR and DWARF:
   per-instance instruction mix (templates and generics as definition plus
   instances), `calls` and `inlined_into` edges, stored as shards per compile
   unit keyed like the cache.
3. **JSON query trees in the CLI** (`koval query --json`): agents and people
   send a structured query, never a query string; no silent defaults; empty
   results kept apart from "not checked".
4. **Build diffs** from the shard manifests: functions added, removed or
   changed between two builds and how their instruction mix changed.
5. **One unified graph** (2026-12-18): the function graph joined with a
   tree-sitter source graph (structure as written: macros, code not compiled
   in this configuration, languages without a compiler view) and Koval's own
   layer (machine instructions, ISA features, SWARog lowerings, CPUID guards,
   provenance), linked through DWARF file:line:column and symbol names. It
   answers "which part of my source produced this AVX2 instruction in this
   binary, and is it behind a CPUID check". Known difficulties: macros and
   inlining break one-to-one mapping; graph size; maintaining grammars.
6. **"Works now, faster later": guided optimisation of what SWARog changed**
   (2026-12-19). SWARog makes the program run correctly first; this item
   tells a person or an AI agent where hand-written code would pay off, and
   checks the result.
   - **Hot sites:** the SWARog report (which function, which intrinsics) is
     joined with a short profile run on the target or under SDE, so the
     output is a ranked list: "these 2 of 1,700 lowered functions take 80% of
     the time". Each entry has file and line (DWARF, debug-info preservation
     above), the target's features and the intrinsics involved.
   - **The SWARog build is the oracle:** a candidate replacement (written by a
     person or proposed by an AI) is accepted only if a differential test on
     that function gives bit-identical results to the SWARog version, on
     random and edge-case inputs, under the target's CPU model, and it is
     faster in the measured profile. The AI is checked, not trusted.
   - **Delivery:** an accepted replacement becomes a signed `.automagicon`
     rule of the link layer (SWARog Ext, symbol substitution), recorded in
     provenance with the test evidence. Everything else stays on SWARog.
   - Motivating case (bitnet.cpp on an Ivy Bridge i5, 2026-12-19): SWARog
     lowered about 1,750 functions; profiling pointed at two. A hand-written
     SSSE3 version of one ternary kernel gave the same text and was faster
     than the lowered AVX2 code, and the first, wrong attempt was caught by
     comparison with the SWARog build.
7. **Code SWARog cannot lower** (inline assembly, `.S` files, prebuilt
   objects; owner, 2026-12-20): `swarog doctor` names each site with file
   and line (DWARF) and the missing feature, and a source scan finds such
   blocks before the build. An AI agent may propose a replacement in C or in
   intrinsics SWARog can lower; it is accepted only if the original under
   Intel SDE and the replacement agree bit for bit (plus the constant-time
   check for crypto code), and it is delivered as an upstream patch or a
   SWARog Ext rule with the evidence in provenance.
8. **KOVAL and SWARog in GitHub Actions** (owner, 2026-12-21): first a
   `swarog doctor` Action that fails or warns when release binaries use
   instructions above a declared minimum CPU without a CPUID guard (research
   2026-12-20 found no Action with guard detection; `elfx86exts`, MIT, lists
   extensions only). Then a SWARog Action that builds release binaries for
   several x86-64 levels from one AVX2 code base (C/C++, LLVM 18 and 19
   first). KOVAL itself as a service called from Actions comes with a public
   server; GitHub's standard Linux runners expose `/dev/kvm` (checked in our
   CI, 2026-12-20).
   Status (2026-12-22): the doctor Action is merged (`action/doctor`), not
   released; its GitHub workflow passes. SWARog
   Action: not started.


Additions (2026-12-18):

- **ISA certificate in the binary** (after proof-carrying code, Necula
  1997): the build records, in `.note.koval`, which instruction-set features
  each function uses and which are behind CPUID guards, so `swarog doctor`
  checks a recorded map instead of guessing; verifiable against the code.
- **Query semantics from Datalog** for the JSON query trees, and control
  dependence from the program dependence graph plus origin tracking for the
  unified graph.

### OxiScript plugin

The agreed plugin contract in `plugins.md`: `oxi.toml` detection, a pinned guest image, `oxi build --json`, exit codes, and `-m<feature>` flags only. Out-of-process plugin protocol first (`koval-plugin`).

### Build hygiene

- Reproducible guest rootfs (snapshot.debian.org pin) and a pinned musl cross toolchain for i686.
- Build Firecracker from its signed source tag instead of trusting the release `SHA256SUMS` alone.
- A C backend `llvm-profdata` chosen per backend (the merge currently uses the Rust toolchain's LLVM).
- **Done and deployed (2026-12-22): `chrono` replaced with `jiff` in the server** (`core/server/src/clock.rs`). The text stored in SQLite has the same form as before (`+00:00`, 0, 3, 6 or 9 fractional digits), so old and new rows compare correctly together; the dated ignore of RUSTSEC-2026-0543 is gone from `deny.toml`.

### GitHub Actions integration

A `koval-action` that runs the probe in CI, submits the build to a self-hosted Koval server and downloads the result. The runner's profile is stable per runner type, so cached builds would hit reliably.

### Incremental builds

Keep `target/` between builds of the same ref and use `--incremental`. Needs artifact storage for the build directory. High complexity, high payoff for large projects.

---

## Later

- **Go plugin** (`GOAMD64`, `GOARM64`, `GOARM` from the CPU flags; PGO through `default.pgo`) and other language toolchains behind the plugin protocol.
- **Shared LLVM link layer:** full LTO, PGO and BOLT against the hardware profile for every LLVM language, including mixed Rust and C programs.
- **BOLT** binary optimization after PGO.
- **Measured GPU fields in the profile**, for a consumer that places work on CPU or GPU
  (OxiScript). An additive change of KHP version 0, measured by `koval-probe` per Vulkan device
  under a hard time limit: `upload_mibs` and `readback_mibs` (MiB/s, copy of a 64 MiB buffer,
  median), `launch_us` (empty dispatch plus wait, median), `compute_gops` (a fixed integer kernel
  such as a 3x3 box blur, 10^9 simple operations per second), `driver_version` (so that a driver
  update invalidates the measurements), and for the CPU `simd_mibs` (a fixed SIMD kernel on all
  cores). `docs/hardware-profile.md`, the JSON Schema and `formats/schema/src/lib.rs` change together.
- **Non-x86 SWARog rungs** (NEON, SVE, RISC-V V).
- **`koval-ops`, an operations assistant** (2026-12-18): a small Rust service
  that reads Koval's events and logs through the JSON API, groups failed
  builds by cause, answers questions from the docs, `koval explain` and the
  error codes, and prepares replies or fixes for a human to approve. Agents
  prepare, a person decides: no autonomous actions on customer systems,
  security incidents and legal reports stay with a human, ticket text is
  untrusted input. Written from scratch (clean-room) from a specification of
  ideas only. Starts when there is someone to support.
- **Code graph follow-ups:** signed binary-to-source anchors in the provenance (after per-artifact attestation), Fortran through flang, a SCIP export or an MCP server over the same JSON, Go and Zig from DWARF.
- **GPU-accelerated LLVM passes.** Speculative; see `ideas/gpu_compilation_research.md`.
- **Hardware-bound licensing** (2026-12-18): by default an adapter to existing
  licence servers (Keygen, Cryptlex, LicenseSpring and similar) that can use
  the probe's hardware profile for tolerant ("is it your device")
  activation; a Koval-native licence server only if a customer asks for it.
  Whether and how strictly a product is bound to hardware is the vendor's
  decision; device fingerprints are personal data under GDPR/ePrivacy.
- **A Koval-built kernel** for the exact machine it runs on (the kernel compiles with clang).

---

## What this will never try to be

A general-purpose CI system. There are excellent options for that. Koval does one thing: it knows the hardware and forges binaries for it.

---

## Contributing

If something on this list matters to you, open an issue before starting, not to ask permission but to avoid duplicating work and to get early feedback on the approach.

Likely to be useful to the most people: provenance and verification, the GitHub Actions integration, incremental builds, more language plugins. Likely to be interesting to work on: BOLT, SWARog families (doc-driven work packages), GPU-accelerated LLVM passes.
