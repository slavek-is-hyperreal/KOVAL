# Continuous integration

GitHub Actions workflows live in `.github/workflows/`. All except `promote`, `swarog-sde`, `rust-latest` and `vm-tests` run on push to `dev` and `test` and on pull requests to `main` (`cacheparams` and `doctor-action` on pull requests only when their paths change), use `permissions: contents: read` and need no secrets. All pin every third-party action by full commit SHA (the version is in a trailing comment). Downloaded tools (LLVM tarballs, gitleaks, Intel SDE) are verified against a pinned sha256.

| Workflow | Jobs | What it does |
|---|---|---|
| `rust.yml` | `fmt`, `clippy-test` | With one fixed Rust version (`RUSTUP_TOOLCHAIN` in the file): `cargo fmt --all --check` (non-blocking, see below); `cargo clippy --workspace --all-targets -- -D warnings` (in `core/server` also: nothing prints past the cleaned messages of `messages.rs`, except what says so with `#[expect(clippy::print_…)]`); `cargo test --workspace`; `scripts/lang.py check` (translation files are current, no Polish text is missing). Firecracker and network tests skip unless `KOVAL_TEST_FC` / `KOVAL_TEST_NETWORK` are set. |
| `swarog.yml` | `plugin` (LLVM 18, 19, 23) | Builds the SWARog plugin and runs `ctest` without Intel SDE (SDE-dependent checks skip). 18: Ubuntu 24.04 packages (18.1.3). 19.1.7 and 23.1.8: official release tarballs, sha256 pinned in the matrix. |
| `swarog.yml` | `nightly-groups` | `scripts/check-nightly-groups.py`: fails when a test group or CTest test is neither run by `swarog-sde` nor listed in the script as an exception with a reason. |
| `swarog-sde.yml` | `equivalence` (LLVM 18, 19, 23, five parts each) | Every night and by hand, not on a push: the equivalence tests against Intel SDE; a test skipped for want of SDE or of the 32-bit C library fails the job. The job summary names the processor of the machine, the flags that change what is checked, the result of each group, and what was skipped and why. A check that this processor cannot make is a SKIP with the reason: SDE 10.17 runs a hand-written `lzcnt` or `tzcnt` on the processor when it has the instruction (`abm`, `bmi1`), whatever chip SDE plays, so the controls that want BSR and BSF there are made only on a processor without it; the table of fused multiply-add special values is compared with the processor itself only where it has `avx512_fp16`. The schedule runs the default branch, `main`: a repair on another branch is not tested at night. Not run at night (reasons in `scripts/check-nightly-groups.py`): `matrix`, `swarog-x86`, `swarog-mutation`, `swarog-isa-tools`, `swarog-rules`, `swarog-helpers-rust`. Does not decide about `main`. |
| `rust-latest.yml` | `latest` | Every night and by hand, not on a push: Clippy and the tests of `rust.yml` with the newest stable Rust, and a warning when it is newer than the fixed version. Does not decide about `main`. |
| `supply-chain.yml` | `guard` | KOVAL Guard on KOVAL's own `Cargo.lock`, with the advisories of the hour, beside cargo-deny (`scripts/guard-own-lock.py`): fails when cargo-deny names an advisory that Guard does not. What only Guard names (it also reads GitHub's entries) is listed. |
| `supply-chain.yml` | `cargo-deny`, `local-paths`, `secrets` | cargo-deny (`deny.toml`: advisories, licenses, bans, sources); `scripts/check-local-paths.sh` rejects machine-specific paths in tracked files, text and binary, judging every match on its own (placeholders such as `/home/developer/` are allowed), and fails when it has no files to look at; `scripts/test-check-local-paths.py` checks that it does reject them; `scripts/test-promote.py` checks that `promote` moves `main` only when every required workflow is green; `scripts/check-probes.py` checks that the served probe binaries were built from the probe source in the tree; gitleaks over the full history. |
| `cacheparams.yml` | `conformance` | With the fixed Rust version of `rust.yml`: `cacheparams/test.sh`, the CPC-1 matrix (gcc, clang, C, C++17, Rust), the Rust tests and the plain example builds. |
| `doctor-action.yml` | `action` | Runs `action/doctor/test-check.sh` (the script with a stand-in doctor, and the commit resolver), then builds `swarog doctor` and runs `action/doctor` on test programs: guarded, unguarded, guarded by a test of the wrong feature, without the operating system check, without section headers, and on a mistyped, a blank-carrying and an unreadable name. |
| `promote.yml` | `promote` | After a push to `test`: moves `main` to the commit when every required workflow passed ([branches-and-releases.md](branches-and-releases.md)). Has `contents: write`. |
| `docs.yml` | `links` | `scripts/check-md-links.py`: offline check of relative Markdown links; `site/pages/build.py --check`: every page of the site, the blog and the generated brand files are what today's data and texts give, the compatibility pages without scripts, style attributes or dead links; `docs/brand/print/build.py --check`: the same for the poster, the stationery and the mail template; `node --test site/blog/test.mjs`: the blog generator; `scripts/check-image-names.py`: the image builders, `server.env.example`, `setup.sh` and `docs/install.md` name the guest images alike (`scripts/test-check-image-names.py` checks that it does fail); `scripts/check-danger.py`: the red frames of root's commands and [emergency.md](emergency.md) say the same in English and Polish, and no other document describes them again (`scripts/test-check-danger.py` checks that it does fail); `scripts/test-release-list.py`: the list of a release is not made from packages it must refuse; `deploy/test-setup.py`: the wizard, `install-service.sh` and `install-panel.sh` against made-up systems (no root, network, Docker or VM); `deploy/blocks/test-build.py`: a [block](install.md#blocks-more-tools-for-the-build-images) is made of made-up packages, and what does not fit its image is refused. |
| `kvm-probe.yml` | `probe` | Reports in the job summary whether `/dev/kvm` exists on the hosted runner. No Firecracker tests run. |
| `vm-tests.yml` | `keys`, `kernel`, `boot`, `image-c`, `image-rust`, `image-plain` (both images without SWARog), `vm` (7 groups), `swarog-plugin` (the same programs from the plugin on plain images), `jailer`, `amd`, `amd-missing`, `amd-again`, `amd-verdict`, `binaries`, `live`, `verdict` | On a push to `test` (and, for the first trials, `dev`): builds the guest kernel from the tree and boots it in Firecracker; builds both guest images, runs the server's VM tests and the jailer's self-test; repeats chosen tests on an AMD processor; installs KOVAL on a clean runner and uses it. Also every third day on `main`, to keep the caches. Does not decide about `main` yet. |

## Known state

- The tree is not rustfmt-clean, so the `cargo fmt --all --check` step has `continue-on-error: true` (the `fmt` job and the workflow stay green). Format in a separate, dedicated commit, then remove that line.
- `clippy-test` installs the `llvm-tools` rustup component (the PGO tests check `llvm-profdata` against rustc's LLVM) and `bubblewrap`, and allows unprivileged user namespaces on the runner, which Ubuntu 24.04 restricts through AppArmor (the fetch sandbox tests run `bwrap`).
- `swarog.yml` pipes each LLVM tarball through a decompressor from the matrix into `tar`. The LLVM 23 `.tar.zst` uses a 1 GiB zstd window, so it is decoded with `zstd -dc --long=31`.
- The support matrix (`matrix`) is not compared with SDE results in CI. It needs the results of the equivalence groups of all four nightly jobs in one directory, made with the very same plugin file, and each job builds its own. Every push checks it without results (rules, rungs, decisions); the committed results are compared by a local `ctest` with SDE.
- `Cargo.lock` is tracked, so builds and `cargo deny` use the same dependency versions everywhere.
- `deny.toml` allows MIT, Apache-2.0 (also `WITH LLVM-exception`), BSD-2/3-Clause, ISC, Zlib, NCSA, UPL-1.0, Unicode-3.0 and Unicode-DFS-2016, plus known per-crate exceptions with a reason (currently `webpki-roots`, CDLA-Permissive-2.0). Ignored advisories are listed in `deny.toml` with a reason and a review date.
- gitleaks reads `.gitleaks.toml`: default rules plus narrow allowlists (by commit and file) for reviewed documentation examples. Never put a secret value in that file.
- The workspace crates declare `license = "MIT"` (matching `LICENSE`) so that cargo-deny can classify them.

## Virtual machine tests (`vm-tests.yml`)

The workflow has not yet run on GitHub: disk space during the image builds and Firecracker on a hosted runner are unproven.

- **The kernel** is built by `core/sandbox/kernel/build.sh` from the pinned kernel.org tarball (sha256 and signature checked) with the committed `config`; the script fails when `olddefconfig` would change that file.
- **Caches.** Kernel: digest of `core/sandbox/kernel` and `scripts/ci-vm-images.sh`. A run on `test` reads caches of `test` and `main` only. Cache entries are not signed: the digest passed between jobs detects damage, not forgery; protection against that is GitHub's branch scoping.
- **Images** are built by the scripts in `plugins/c` and `plugins/rust` and get the program of the plugin; their key is a digest of that folder, `formats/plugin/tools`, SWARog, the test fixtures, the helper script and the ISO week, so Debian's security updates arrive at least weekly.
- **Nothing is skipped quietly.** A VM test that prints `skipped:` fails its job; so do a wrong number of tests and a gated test that is in no group (`python3 -I scripts/ci-vm-tests.py check`).
- **AMD.** GitHub does not let a workflow choose a processor. Each part starts 3 times, then up to 6 more; with no AMD the run fails and says so: run all jobs again (not only the failed ones).
- **Live.** The job adds the provenance signing keys as a step of its own, because `deploy/setup.sh` does not make them. It runs on Ubuntu 26.04 and signs in with a break-glass token; the sign-in of a person and the one-time code are not covered.
- **What stays local:** `deploy/test-two-machines.sh`, `deploy/test-upgrade.sh` (upgrade and way back with two real server programs), `deploy/web/test-caddy.py` (needs Caddy), measurements, anything that touches a running server.

## Local equivalents

```bash
scripts/check-local-paths.sh
python3 -I scripts/test-check-local-paths.py
python3 -I scripts/test-promote.py   # needs jq
python3 -I scripts/test-check-nightly-groups.py
python3 -I scripts/check-nightly-groups.py
cacheparams/test.sh       # needs gcc, clang, cmake, cargo
python3 -I scripts/check-md-links.py
python3 -I scripts/check-image-names.py && python3 -I scripts/test-check-image-names.py
python3 -I deploy/test-setup.py
python3 -I site/pages/build.py --check
python3 -I scripts/check-probes.py
python3 -I scripts/test-guard-own-lock.py
scripts/lang.py check     # needs a debug build of koval: cargo build -p koval-cli
cargo deny check          # needs cargo-deny
```

## Recommended branch protection for `main`

- `main` is moved only by `promote`, after the required workflows passed on `test` ([branches-and-releases.md](branches-and-releases.md)). Protection must let that fast-forward push through and refuse direct pushes by people.
- Block force pushes and branch deletion.
- Publish releases only as signed tags (`git tag -s`); protect `v*` tags with a tag ruleset so they cannot be moved or deleted.
- Settings, Actions, General: default workflow token set to read-only; require approval for workflows from outside collaborators; allow only actions pinned by SHA where the setting is available.
- Enable secret scanning with push protection, Dependabot alerts, and private vulnerability reporting.
