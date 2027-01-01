# Build plugins (design, draft)

Status: design draft for the `dev` branch. The in-process backends (Rust, C/C++),
the Firecracker sandbox and [builds of C, C++ and Rust by a plugin](#a-plugin-in-a-build)
are implemented; the rest of the out-of-process plugin
protocol and everything marked planned are not.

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

Every job runs in this order. Only phase 2 runs untrusted code. This is the target design; today the source allow-list of phase 0 is planned (see the roadmap) and not a configurable feature yet, and the Rust fetch phase runs `cargo vendor` in a `bwrap` sandbox on the host, where `Cargo.lock` may name only crates.io sources, instead of in a VM. Phase 2 works as described. In phase 3 the links of libraries are listed by the build and made by the host, and the SHA-256 is that of the packed archive.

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

## Making and examining a package (`koval plugin`)

Done: the `.kovalplugin` file and the commands for its author and for the
administrator. The server imports packages and asks for consent
([api.md](api.md#plugins)), and builds use the image of a language plugin
([below](#a-plugin-in-a-build)). All four commands work on local files and talk
to no server.

```sh
koval plugin keygen --publisher acme --name "Acme tools" --keys ~/acme-keys
koval plugin pack  my-plugin/ --publisher ~/acme-keys/publisher.json --output out/
koval plugin sign  out/acme-scan-1.0.0.kovalplugin-unsigned --keys ~/acme-keys --output out/
koval plugin check out/acme-scan-1.0.0.kovalplugin --publisher publisher.json
```

**Keys.** `keygen` makes one ML-DSA-87 and one SLH-DSA-SHA2-256s key and the
publisher file `publisher.json`, in a new folder with mode 0700; each secret key
is one file with mode 0600, as the provenance keys of a server are kept. A
secret key is never an argument and never printed; `sign` refuses a folder or a
key file that others can read. Give `publisher.json` to administrators and let
them compare its key ids over a second way. Changing keys (renewal) has no
command yet.

**`pack`** takes a folder with `manifest.json` and the files it lists, and
nothing else: an unlisted file, a link or a private key is refused.
`manifest.json` is the manifest of the format without `signers`, `bytes` and
`sha384` (`pack` fills them in; `lang` of documentation and translations may be
left out). `created` comes from `manifest.json`, not from the clock, so the same
files and the same publisher file give the same bytes. The result is not signed
and no server takes it.

**`sign`** adds both signatures (they are randomised, so two signed files differ
in them) and reads the result back as the server will.

**`check`** says `ERROR`, `NOT ALL COULD BE JUDGED`, `warnings` or `nothing
found`, never "safe". Exit 20, 21, 5 and 0 (the first that applies); what was
not looked at or cannot be judged is never a success. `--json` gives one document of type `plugin_check` with every finding
and a stable `code`. `--against OLD.kovalplugin` shows what is new, `--all`
lists everything. Without `--publisher` the signatures are not checked and the
result is never `nothing found`. With it, a file that this publisher did not
sign, or that is not signed, is an error. The root image and the drives are squashfs;
`unsquashfs` unpacks them inside `bwrap`, without network, into a temporary
folder (`TMPDIR`) that needs room for the whole unpacked image. Without these
two programs the image is reported as not looked at.

What it looks for:

| Shown one by one | Counted |
|---|---|
| a script that uses `curl`, `wget`, `nc`, `git clone` or `/dev/tcp` and an address not in `sends_to`; eval of decoded text | programs that import network functions, `dlopen`, `ptrace`, `mount` |
| a network system call made by a program itself, past the C library | set-user-id and set-group-id files |
| packed programs, programs without a section table | programs that fetch (in a language), programs of no distribution package |
| private keys, a missing `entry`, a pass plugin that is missing or for another LLVM | addresses elsewhere, system calls with an unreadable number, private key text among the constants of a program (the self-tests of crypto libraries) |

A C library is known by what it exports, never by its name or by the package
list of the image (which is the author's word); such files are named on one
line, and their system calls are not examined. A program is never taken for one:
a file linked as a program, one in a folder `bin` or `sbin`, and the file that
`entry` leads to, also through links. What is taken
for one is not examined, so more of them are named than of other kinds: 10 by
`check`, 30 in the consent, and `--all` lists every one.

**What it cannot find.** The reading of programs and scripts is rough: it looks
for common signs and is not an analysis. A program that does its harm only in one
case, or that hides what it does, can pass. `pack` does not look inside the root
image or drives: run `check`. The VM is the protection, not this command.

## What the server looks at

At every import the server looks into the package as `koval plugin check` does,
and the text of the consent shows what it found: errors first, then warnings,
then counts beside those of the version in use. It also names every part of the
manifest that decides what the plugin can do or needs. A finding refuses
nothing: the person decides.

- The images are unpacked in one sandbox (`bwrap`, `unsquashfs`) and read in
  another, which sees only these files, has no network and can write nothing.
- What could not be unpacked or read is said ("not all could be judged"), never
  passed over; without `unsquashfs` on the server that holds for every image.
  What the server saw itself (an image that could not be unpacked,
  attributes that are not read, a reading that did not end) stands first, as
  "KOVAL SAW ITSELF", and no number of other findings shortens it. Of the rest a
  few of each kind are named, first those that say different things, and the
  number of all.
- An import has a time that grows with the package, 14 minutes in all for one
  of 2 GiB, for all images together. No other import runs
  meanwhile, and nothing can be thrown away. When the look runs out of time, the consent says that not all could be judged, and
  shows what was found until then. A compiler pass has at most 16 drives.
- The consent holds for the findings that were shown: when the record changes in
  between, nothing is done.
- The limits are those of the command: it is a hint for a person, no proof.

## A plugin in a build

What works: enabled plugins of the kinds `language` and `scanner`, and the compiler pass `swarog`. A language whose id is `c` or `rust`
gives the root image of every build of that language, in place of
`KOVAL_FC_ROOTFS_C` or `KOVAL_FC_ROOTFS`; one with another id brings a language
that KOVAL did not know. The image is copied for each VM and
compared with the signed manifest on the way; no VM starts with an image that
differs, and the plugin is switched off. The job then fails, except where the
image differs only at the second build of a job (with SWARog) and the project
says `on_violation = "warn"`: the first build is the result then, with a
warning, and it is not cached.

- The job is written down as one of this plugin, so a block stops it, and its
  result is not given out or reused afterwards. The plugin's digest is in the
  cache key and in the [signed statement](provenance.md).
- The policy is asked again before the result is kept. One that was made stricter meanwhile holds: the build fails with
  `KV-B0013`, and nothing of it is signed or cached.
- Off or blocked, it does not quietly give way to the server's own image: builds
  of the language fail with `KV-B0013` until a version is authorized or this one
  is removed. Then the server's own image is used again. A version that an
  update replaced stops nothing and does not come back by itself; whoever wants
  it again authorizes it. The text of a removal says which of these follows.
- **It builds with its own program:** KOVAL starts the machine and
  hands a request to the `entry` of the manifest (`formats/plugin/PROTOCOL.md`).
  An image without that program fails the build; KOVAL's own script does not step
  in.
- **Its manifest describes the language** in place of the server: `detect`,
  `targets`, `options`, `pgo`, `cache_values`, `pass_default` and `hooks`.
  `default_timeout_secs` can only lower the server's time limit.
- It must ask for `source.read`, `hardware.read` and `output.write`, read version
  0 of the hardware profile, use the `fetch` and `flags` of the built-in language,
  and need no more memory than `KOVAL_FC_MEM_MIB`.
- What the server still knows of C by itself: how flags are computed, the checks
  of 32-bit results, SWARog, and to which build system `cmake_args`,
  `configure_args`, `make_args` and `meson_args` belong (a file it does not know takes none).
- What it still knows of Rust: how flags and features are computed, SWARog,
  `Cargo.toml` as far as it says what to build and which program goes back, and
  `Cargo.lock`: KOVAL itself fetches the crates, from crates.io only, with the
  `cargo` of the server and not that of the plugin. The profiles of a
  profile-guided build are merged by the server's `llvm-profdata` too
  (`KOVAL_LLVM_PROFDATA`), so its LLVM must be that of the plugin's Rust.
- **Which language a project is of:** the first that has one of its files. Asked
  are the languages that the policy names (`koval admin plugin policy --language`),
  in its order, then Rust and C, then the other plugins by their ids. So a new
  plugin takes no project from another language before an administrator says so.
  A project with a `Cargo.toml` is never one of the language `c`.
- **A language with an id of its own** gets its flags and dependencies in one of
  the two ways that KOVAL has: `"flags": "cflags"` with `"fetch": "none"`, or
  `"flags": "rustflags"` with `"fetch": "cargo"`, for 64-bit and 32-bit x86 or the
  targets of Rust (the list in `core/server/src/targets.rs`). A target beyond that list is refused also when a manifest names
  it: KOVAL has no flags and no checks for it. Others are refused, and so is one of the second kind that
  names another file than `Cargo.toml` or has options. `plugins/example` is the smallest one: a
  program of 60 lines and a manifest.

**Making the plugins `c` and `rust`.** `plugins/c/build.sh` and
`plugins/rust/build.sh` take a finished image, add the program and pack it
(`formats/plugin/tools/build.sh`); they need no network and no root. `data/tools.json` in the package says what the
main tools are for, `data/packages.txt` lists every package of the image. Then sign the
package, import it and ask for consent. Until somebody consents, the language is
built as before with `KOVAL_FC_ROOTFS_C` or `KOVAL_FC_ROOTFS`, and so it is again
when the plugin is removed.

```sh
plugins/c/build.sh --image koval-c.squashfs --sha256 HEX --publisher publisher.json --koval "$(command -v koval)" --output out/
plugins/rust/build.sh --image koval-rust.squashfs --sha256 HEX --publisher publisher.json --koval "$(command -v koval)" --output out/
```

**The list of a release.** An installer that nobody sits at lets the project's publisher and plugins in with
`server admin release LIST --from FOLDER` ([emergency.md](emergency.md)). LIST comes with the release, belongs to root and
nobody else can write it; FOLDER holds the files, which are only compared with it:

```json
{"schema": 1, "release": "0.1.0",
 "publishers": [{"id": "koval-project", "file": "publisher.json", "keys": ["<key id>", "<key id>"]}],
 "plugins": [{"id": "c", "version": "0.1.0", "file": "c-0.1.0.kovalplugin", "digest": "sha384:...", "grants": {}}]}
```

`scripts/release-list.py` makes the list out of finished packages ([branches-and-releases.md](branches-and-releases.md#plugins-of-a-release)).
`keys` are the ids of all keys in the publisher's file, `digest` is the plugin's digest, `grants` its rights for roles, written
out also when there are none. A file that differs is not let in, and the command ends with 1. A second run changes nothing. What
somebody has decided on this server stays: a plugin that was switched off, blocked or removed, a newer version, other
rights, a revoked publisher (`LEFT AS IT IS`, exit 0); a publisher with other keys than the list waits for a person (exit 1).
The record says `release list`, not `root`.

**A scanner** reads the finished files of a build in a machine of its own, with
no network and nothing of the source, and says which instructions the target
processor lacks and which of them run only after a CPUID test.

- **Which one:** the scanner that the policy names (`koval admin plugin policy
  --scanner ID`), else an enabled plugin with the id `doctor`, else KOVAL's own
  scan in a child process of the server. Exactly one reads a build; a policy with
  two of them fails every build.
- **What it must do:** answer for every x86 program and static library that KOVAL
  itself found in the result, with sums that are right. A scanner that is switched
  off, blocked or missing while the policy names it, that crashes, takes too long
  or gives an answer of another form fails the build with `KV-B0013`. That also
  holds with `[swarog] enable = "scan"`, where KOVAL's own scan only warns when it
  breaks down. A scanner that says "nothing found" in the right form is believed.
- **What stays with KOVAL:** what a finding means (`on_violation`, exceptions, the
  rebuild with SWARog, libraries that are left out) and the list of the files that
  nobody read: scripts, archives, programs for other processors.
- With a scanner in the policy, a project cannot switch the scan off. A result for
  another processor than x86 has nothing for it to read and goes on, with the
  warning that nothing was checked, unless it holds an x86 program after all.
- `--every-file-scanned`: a build fails when it returns a file that can be run or
  unpacked and that nobody read. It needs no scanner plugin.
- The job is written down as one of this plugin; its digest is in the cache key, in
  the signed statement and, when it read anything, in
  `build_metadata.swarog.scanned_by`. A result without an x86 file starts no
  second machine.
- It costs one more start of a VM for each build that is scanned, two when the
  build is repeated with SWARog. It has the memory of `KOVAL_FC_MEM_MIB`, where
  KOVAL's own scan may take 4 GiB: a program of hundreds of megabytes may need a
  larger setting. The scan ends after 30 minutes at the latest.

`plugins/doctor/build.sh` makes the plugin `doctor`: the program that it holds is
the code of KOVAL's own scan, so both find the same. Its image is a few Debian
packages out of a finished C or Rust image, about 13 MB.

```sh
plugins/doctor/build.sh --base koval-c.squashfs --base-sha256 HEX --publisher publisher.json --koval "$(command -v koval)" --output out/
```

**The compiler pass `swarog`** gives builds SWARog in place of the one that the
build images hold.

- **When:** only a build that is made with SWARog gets its disk (`[swarog] enable = true`,
  or the rebuild of `"auto"`). The files stand there under the paths that they have
  in an image, for this one build and read-only.
- **For whom:** the languages that it names (`change.build:c`, `change.build:rust`) and
  whose `hooks` name an LLVM that it provides. It must be made for exactly the
  compiler of the image: for C the same version of LLVM 19, for Rust the same
  `rustc`. Otherwise SWARog cannot be applied, and the message names both.
- **Without the plugin** all is as before: the SWARog of the image is used. An image
  made with `SWAROG=0` (`plugins/c/build-c-image.sh`, `plugins/rust/build-rust-image.sh`)
  has none; then a build that needs it fails and says so.
- **Off, blocked or spoiled**, it does not quietly give way to the one of the image: SWARog
  cannot be applied, and the message says why. Builds that need no SWARog go on. A block
  cancels every running job that could have used it; one that began before it was only
  switched off goes on with it. Removed, all of its versions: that of the image again.
- A result is one of this plugin when it was built with SWARog: then it stands in the
  signed statement and in `build_metadata.swarog.package`, and a block meets it. A
  program that needed no SWARog is not taken away by a block. The plugin's digest is
  in the cache key of every build that could have used it.

`plugins/swarog/build.sh` takes the files out of a finished C image and a finished
Rust image that hold SWARog, where it was built and tested; it compiles nothing.
`koval plugin check` warns that it cannot tell the LLVM of the pass for Rust: the file
does not name one, as rustc brings its own. KOVAL compares the compilers before a build.

```sh
plugins/swarog/build.sh --c-image koval-c-swarog.squashfs --c-sha256 HEX --rust-image koval-rust-swarog.squashfs --rust-sha256 HEX \
    --publisher publisher.json --koval "$(command -v koval)" --output out/
```

## The interface of a plugin

A plugin can answer questions under KOVAL's address: `/plugins/<id>/api/...`. All plugins have the same way, ours too. For
programs: [api.md](api.md#the-interface-of-a-plugin). For people and agents:

```sh
koval plugin call                                  # what you may ask, of which plugin
koval plugin call doctor report JOB                # what the doctor found in this build
koval plugin call doctor findings JOB --filter needs=avx2 --json
koval plugin call doctor report JOB --all          # a build of somebody else (administrators)
koval plugin call swarog instructions --filter cpu=x86-64 --filter llvm=19 --search pshufb
```

**For the author.** The manifest declares actions and routes; `plugins/doctor/manifest.json` has both kinds:

| `answer` | Gives | Needs |
|---|---|---|
| `file` | a data file of the package: JSON, at most 4 MiB. A list of objects can be filtered, searched, sorted and read in pages | an action with the scope `global` |
| `result` | what the plugin returned for one build, or the part that `select` names | `job_access`, which names the job in the path and says which right to the build is needed: `job.read`, or `artifact.read` for a plugin that has this permission |
| `run` | would run the plugin for one question | not in this version: the address answers `501` |

- An action begins with the plugin's id. `suggest` only proposes roles: **nobody has it until it is given**: by an administrator with the consent,
  `koval admin plugin authorize DIGEST --grant doctor.report.read=koval-read`, or by root with the list of a release.
- What a list can be asked (`filter`, `required_filter`, `search`, `sort`) stands in the questions of `function` that name the route.
- `limits.answer_kib` can only lower the limit of 1 MiB.
- No code of the plugin runs for a request, and nothing about the person or their token is handed to it.

**The result of a scanner** is made from the record that KOVAL checked, decided on and signed (`build_metadata.swarog`), so it has the
same form for every scanner:

| Part (`select`) | One entry |
|---|---|
| `/report` | a file: `file`, `verdict`, and for what was read `instructions`, `outside` (the target lacks them), `guarded` (behind a proven CPUID test), `unguarded`, `unknown`, `listed` |
| `/findings` | an instruction that the target lacks: `id`, `file`, `address`, `instruction`, `needs`, `function` where it has a name. The first 20 of each file |

`verdict` is `fits`, `needs_action` (something is not behind a proven test; whether the build was accepted all the same is the
project's setting), `incomplete` (not read in full), `left_out` (a library that KOVAL took out of the result) or `not_read`. A
report may hold anything that the scanner has read, such as names of functions. Of a language plugin nothing is recorded yet.

## What does not work yet

Other compiler passes and notifiers can be authorized and
take part in no build; the consent says so.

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

### Translations (every plugin brings its own)

A plugin is translatable from its first version, and Koval itself needs no
change for it: next to the manifest stands `lang/<code>.po`, one gettext file
per language. This is the same rule as inside Koval, where every crate with
texts for people has its own `lang/` directory (see
[translations.md](translations.md)). In the protocol a message for people is
`{ "text": "cannot find {file}", "args": { "file": "Cargo.lock" } }`: the
English text with named arguments. Core looks the text up in the files of that
plugin only, in the reader's language, and shows it in English when there is no
translation. The files are data from the plugin: control characters are removed
before anything is shown. Reading them from a plugin image is part of step P1
**(planned)**; crates inside the repository work this way today.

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

**Status: done.** `core/server/src/backend/mod.rs` defines the trait and
`core/server/src/backend/rust.rs` holds `RustBackend`. The signatures differ from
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

## Cache key (plugin protocol)

This is the key for the out-of-process protocol. The in-process backends use the key described in [architecture.md](architecture.md#cache-key-and-optimization-mapping) (backend, toolchain identity, SHA-256 of the booted guest image, and so on). The planned key is the SHA-256 of canonical JSON with these fields:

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

## Toolchains inside the microVM

**Today** each backend has its own guest root filesystem: the Rust image
(Debian 13 with the pinned Rust toolchain, `KOVAL_FC_ROOTFS`) and the
C/C++ image (`KOVAL_FC_ROOTFS_C`), both with the SWARog plugin; the SHA-256 of the image that was booted is
part of the cache key. **Planned** for the plugin protocol: the guest root
filesystem provides only the base system and C/C++ tools, and language
toolchains come on a separate **read-only toolchain drive** for each plugin
version:

- **Rust:** a pinned rustup toolchain with its targets (musl, i686, armv6,
  ...) and `llvm-tools`, checked against the hashes in rustup's signed
  channel manifest. `llvm-profdata` from `llvm-tools` matches rustc's LLVM,
  which PGO requires.
- The drive's digest is part of the cache key. `tool_versions` runs inside
  the VM, against that drive.
- **Fetch phase (planned as a VM):** a separate VM with egress limited to allow-listed
  registries. It runs `cargo fetch` / `cargo vendor` and writes the vendored
  dependencies to the input disk. It reads the repository's
  `.cargo/config.toml` and `rust-toolchain.toml`, so it must never run on
  the host.
- **Build phase:** `cargo build --offline --locked`, with no network.

## C/C++ backend (done: x86_64 and i686, microVM only)

Implemented in `core/server/src/backend/c.rs`, `plugins/c/guest-build-c.sh`
and `core/server/src/sandbox/mod.rs`.

**Detection** (in the repository root; the first match wins): `Cargo.toml`
(Rust backend, even if a `Makefile` also exists) > `CMakeLists.txt` >
`meson.build` > `configure` (autotools) > `Makefile`. Meson is not in the image; it
comes from the [block](koval-toml.md#tools-that-the-build-image-does-not-have-image-blocks)
`meson`, also when the plugin `c` builds. On a server without that block a
project with a `meson.build` is refused with a clear message, unless another
language takes it.

**Image.** The guest root filesystem is the Debian trixie C/C++ image
(gcc 14, clang 19, cmake 3.31, make, llvm-profdata 19), built by
`plugins/c/build-c-image.sh` with the SWARog pass plugin compiled inside
it against Debian's LLVM 19 (`/usr/lib/koval/swarog/`, manifest
`/etc/koval/swarog.json`). Set it with
`KOVAL_FC_ROOTFS_C`; `KOVAL_FC_ROOTFS` stays the Rust image. The cache key
uses the SHA-256 of the image that was actually booted. The image has no
ninja, so CMake uses the "Unix Makefiles" generator; with the block `meson`, which
has it, CMake uses Ninja.

**No network.** Unlike Rust there is no list of dependencies that KOVAL could
read. They are in the repository, or they are fetched before the build because
somebody named them: git submodules when `koval.toml` or the request asks
([koval-toml.md](koval-toml.md#git-submodules-source)), other sources in
[`[[fetch]]`](koval-toml.md#sources-the-build-would-download-fetch). The host hashes an archive while it arrives
and unpacks it in a process of its own (bwrap: no network, only the archive and
one empty directory); the VM gets the sources as `/run/in/fetched/<name>`. A
download that nobody named fails inside the VM. When a CMake build fails, the
guest runs its configure step once more only to list the declared downloads
(`cmake --trace-expand`, at most 60 s) for KOVAL's suggestions.

**Guest flow** (`guest-build-c.sh`; all inputs are NUL-separated files on
the control disk, nothing goes through `eval` or shell parsing):

1. Load `env` (`CC`, `CXX`, `CFLAGS`, `CXXFLAGS`, `LDFLAGS`, rule `env`).
   `CC`/`CXX` default to `gcc`/`g++`, or `clang`/`clang++` for PGO jobs.
2. `cmake`: `cmake -S src -B /run/in/build -DCMAKE_BUILD_TYPE=Release
   -DCMAKE_INSTALL_PREFIX=/usr`, `cmake --build`, `DESTDIR=stage cmake
   --install`. `autotools`: `configure --prefix=/usr` run in
   `/run/in/build` (out of tree; the script itself is untrusted code that
   runs in the VM), `make`, `make install DESTDIR=stage`. `make`: build in
   the disposable source copy, `make install DESTDIR=stage prefix=/usr`;
   without an `install` target, the executables the build created in the
   top-level directory are taken.
   `meson`: `meson setup --prefix=/usr --libdir=lib --buildtype=release
   --wrap-mode=nodownload`, `meson compile`, `meson install --destdir stage`.
   Arguments of `configure`, `make` and `meson` (`koval.toml` `[c]` and the request,
   validated on the host) are passed as words of their own.
3. Collect: every regular executable in `stage/usr/bin`, and the libraries
   (`*.so*`, `*.a`), headers, pkg-config and CMake package files of
   `stage/usr`; library links are listed in `.koval-links` and made by the
   host. With the job's `binary` set, only that program and the shared
   libraries it loads. Only these files leave the VM, through the strict
   extractor. The archive layout is in `api.md`, section 3.

**Blocks.** With blocks the control disk has the file `blocks`, `device name` in
each line. `guest-init.sh` mounts each one read-only at `/run/blocks/<name>` and
lays its `usr` over `/usr` before the files of a compiler pass and before anything
of the project. Code: `core/server/src/blocks.rs`; the file is made by
`deploy/blocks/build.sh`.

**Flags.** `CFLAGS`, `CXXFLAGS` (C flags first) and `LDFLAGS` come from the
matching `koval.toml` rules (`cflags`, `cxxflags`, `ldflags`, see
`docs/koval-toml.md`). Flags are single tokens; whitespace or NUL in a flag
fails the job. `c_feature_flags(&["sse4.2","avx",...])` maps canonical CPU
feature names to `-m...` flags plus `-mtune=generic`; the default hardware rules
use it to derive the flags from the profile for C/C++ builds as well.

**Determinism.** GNU C defaults to `-ffp-contract=fast`, which fuses
`a*b+c` into FMA and changes results between machines with and without FMA.
Koval therefore appends `-ffp-contract=off` whenever `-mfma`, `-march=` or
`-mcpu=` is present and the project did not choose a contraction mode.
Koval never adds `-ffast-math`, `-Ofast` or similar; a project that adds
them itself owns the consequences.

**PGO (clang).** `pgo_instrument` adds `-fprofile-instr-generate=<dir>/koval_%m.profraw`
to compile and link flags; `pgo_optimize` adds
`-fprofile-instr-use=/run/in/meta/merged.profdata`. Known gap: the server
merges uploaded `.profraw` files with `crate::pgo::llvm_profdata_path()`,
which matches **rustc's LLVM (23)**, while the guest clang is **19**. An
indexed profile written by a newer LLVM may not be readable by clang 19.
Until the merge step can choose the tool per backend (the job record does
not store the backend yet), a server that builds only C should set
`KOVAL_LLVM_PROFDATA` to the guest's `llvm-profdata-19`. gcc PGO
(`-fprofile-generate` / `-fprofile-use`, `.gcda` files) is a different
format and is out of scope for phase 1.

**Targets.** `x86_64-unknown-linux-gnu` and `i686-unknown-linux-gnu`; any
other `target` fails the job. What a C target is, is written in one place,
`core/server/src/ctarget.rs` (the planner, the worker and the SWARog plan ask it).
The 32-bit toolchain is part of the C image (it adds about 70 MB to the
squashfs, 342 to 412 MB; `/usr/lib/koval/i686`, from `plugins/c/i686/`): `gcc-multilib` and `g++-multilib` of Debian 13, a
Debian 12 i386 sysroot, wrappers under the usual compiler names, a CMake
toolchain file and SWARog wrappers. The sysroot exists because plain `gcc -m32`
of Debian 13 makes programs that need `GLIBC_2.38` and, for C++,
`GLIBCXX_3.4.32`, which Debian 12 does not have. After the build every returned
file must be 32-bit and within Debian 12's symbol versions. Flags and limits:
[koval-toml.md](koval-toml.md#32-bit-x86-i686-unknown-linux-gnu). Rust jobs use
`i686-unknown-linux-musl`. Host builds (`KOVAL_SANDBOX=host-unsafe-dev`) are
refused for C.

**SWARog mode.** After an x86 build the host scans the returned binaries
against the profile. With `[swarog] enable = "auto"` (default) an
out-of-target build is rebuilt once with `KOVAL_SWAROG=1`. In that mode:

- `CC`/`CXX` are the image's wrappers (`clang-19 -fpass-plugin=...`), with
  `SWAROG_TARGET_CPU=x86-64` and `SWAROG_TARGET_FEATURES` from the profile
  (`+sse2` when the profile names nothing above the baseline). A
  32-bit build uses `/usr/lib/koval/i686/swarog/cc` and `c++` with
  `SWAROG_TARGET_CPU=pentium-m` (`i686` without SSE2, then `-sse2` for an empty
  list).
- The guest script checks that the plugin exists and passes `CC`/`CXX` on
  make's command line for plain Makefiles.
- It returns the pass's reports in `$OUT/.koval-swarog/`, which are not part
  of the artifact.

The worker decides and records the result (`build_metadata`). See
`plugins/swarog/docs/koval-integration.md`.

**Test fixtures:** `core/server/tests/fixtures/c/` (next to the server crate's
tests, found through `CARGO_MANIFEST_DIR`): `cmake-simd`, `make-cpp` and
`cmake-avx2` (an AVX2 kernel with no fallback, for SWARog), and for 32-bit x86
`i686-make`, `i686-cmake`, `i686-autotools`, `i686-asm64` (x86-64 assembly, must
fail) and `i686-dispatch` (run-time dispatch to AVX2); for assembly files, in 64-bit and
32-bit builds, `asm-make`, `asm-cmake`, `asm-sse` and `asm-refused` (AVX2 in a `.S` file, must fail); all 0BSD except the generated
`i686-autotools/configure`, which carries autoconf's notice. For Rust, `core/server/tests/fixtures/rust/`:
`avx2-demo` (AVX2 intrinsics) and `asm-demo` (a `.S` file compiled by a build script).

## Planned: OxiScript plugin (agreed with the OxiScript project, 2026-12-17)

OxiScript: <https://github.com/slavek-is-hyperreal/oxiterm> (compiler `oxi`, [OxiScript docs](https://github.com/slavek-is-hyperreal/oxiterm/tree/main/docs/oxiscript)).

Not implemented yet. Order: this plugin first; remote test builder (B) after
provenance signatures; signed isolate micro-binaries (C) after that.

- **Detection:** `oxi.toml` takes priority over `Cargo.toml` (an OxiScript
  project may contain Rust crates), then the C build systems.
- **Guest image:** Debian 13 + Rust 1.101.0 with `wasm32`, the `oxi` compiler
  pinned to an `oxiscript-v*` tag (and commit), w2c2 (MIT) from pinned
  sources, gcc/clang. The crates of the built-in `rust:` modules are vendored
  when the image is built. A project's own `./crates/*` go through Koval's
  fetch phase.
- **Invocation:** `oxi build --json --target <triple> [--cc-flag <f>]...`.
  - Koval passes only `-m<feature>` flags. No `CFLAGS` from the
    environment.
  - `oxi` enforces its own allow-list (`-O<n> -ffp-contract=off
    -fno-strict-aliasing`, `-m<feature>`; never `-ffast-math`, `-Ofast` or
    `-funsafe-math-*`).
  - i686 requires SSE2 (`-msse2 -mfpmath=sse`). **Without SSE2 the build is
    refused** (x87 is not IEEE-identical), both by Koval and by `oxi`.
- **Output** (`schema: 1`, JSON on stdout, logs on stderr):
  - `status`, `exit`, `entry`, `target`, `opt`;
  - `artifacts[]`: relative `path`, `kind` (wasm|native|report), `sha256`,
    `bytes`;
  - `tools`: oxi tag and commit, rustc, w2c2 revision, cc and the first line
    of `cc --version`, sha256 of the vendored `rust:` Cargo.lock. All of it
    goes into the cache key;
  - `flags.cc`: the complete effective list;
  - `diagnostics`;
  - `timings`: the only non-deterministic field, never hashed.
- **Exit codes:** 0 ok, 1 compile errors, 2 usage/environment, 5 policy
  refusal (3 and 4 are reserved by OxiScript).
- **Determinism:** honours `SOURCE_DATE_EPOCH`; no absolute paths or
  timestamps in artifacts. This allows authorisation by build result
  (compare the hashes of two independent builds).
