# Continuous integration

GitHub Actions workflows live in `.github/workflows/`. All except `promote` run on push to `dev` and `test` and on pull requests to `main` (`cacheparams` and `doctor-action` on pull requests only when their paths change), use `permissions: contents: read` and need no secrets. All pin every third-party action by full commit SHA (the version is in a trailing comment). Downloaded tools (LLVM tarballs, gitleaks) are verified against a pinned sha256.

| Workflow | Jobs | What it does |
|---|---|---|
| `rust.yml` | `fmt`, `clippy-test` | `cargo fmt --all --check` (non-blocking, see below); `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace`. Firecracker and network tests skip unless `KOVAL_TEST_FC` / `KOVAL_TEST_NETWORK` are set. |
| `swarog.yml` | `plugin` (LLVM 18, 19, 23) | Builds the SWARog plugin and runs `ctest` without Intel SDE (SDE-dependent checks skip). 18: Ubuntu 24.04 packages (18.1.3). 19.1.7 and 23.1.8: official release tarballs, sha256 pinned in the matrix. |
| `supply-chain.yml` | `cargo-deny`, `local-paths`, `secrets` | cargo-deny (`deny.toml`: advisories, licenses, bans, sources); `scripts/check-local-paths.sh` rejects machine-specific paths in tracked files (placeholders such as `/home/developer/` are allowed); gitleaks over the full history. |
| `cacheparams.yml` | `conformance` | `cacheparams/test.sh`: the CPC-1 matrix (gcc, clang, C, C++17, Rust). |
| `doctor-action.yml` | `action` | Builds `swarog doctor` and runs `action/doctor` on a guarded and an unguarded test program. |
| `promote.yml` | `promote` | After a push to `test`: moves `main` to the commit when every required workflow passed ([branches-and-releases.md](branches-and-releases.md)). Has `contents: write`. |
| `docs.yml` | `links` | `scripts/check-md-links.py`: offline check of relative Markdown links. |
| `kvm-probe.yml` | `probe` | Reports in the job summary whether `/dev/kvm` exists on the hosted runner. No Firecracker tests run. |

## Known state

- The tree is not rustfmt-clean, so the `cargo fmt --all --check` step has `continue-on-error: true` (the `fmt` job and the workflow stay green). Format in a separate, dedicated commit, then remove that line.
- `clippy-test` installs the `llvm-tools` rustup component (the PGO tests check `llvm-profdata` against rustc's LLVM) and `bubblewrap`, and allows unprivileged user namespaces on the runner, which Ubuntu 24.04 restricts through AppArmor (the fetch sandbox tests run `bwrap`).
- `swarog.yml` pipes each LLVM tarball through a decompressor from the matrix into `tar`. The LLVM 23 `.tar.zst` uses a 1 GiB zstd window, so it is decoded with `zstd -dc --long=31`.
- `Cargo.lock` is tracked, so builds and `cargo deny` use the same dependency versions everywhere.
- `deny.toml` allows MIT, Apache-2.0 (also `WITH LLVM-exception`), BSD-2/3-Clause, ISC, Zlib, NCSA, UPL-1.0, Unicode-3.0 and Unicode-DFS-2016, plus known per-crate exceptions with a reason (currently `webpki-roots`, CDLA-Permissive-2.0). Ignored advisories are listed in `deny.toml` with a reason and a review date.
- gitleaks reads `.gitleaks.toml`: default rules plus narrow allowlists (by commit and file) for reviewed documentation examples. Never put a secret value in that file.
- The workspace crates declare `license = "MIT"` (matching `LICENSE`) so that cargo-deny can classify them.

## Local equivalents

```bash
scripts/check-local-paths.sh
python3 -I scripts/check-md-links.py
cargo deny check          # needs cargo-deny
```

## Recommended branch protection for `main`

- `main` is moved only by `promote`, after the required workflows passed on `test` ([branches-and-releases.md](branches-and-releases.md)). Protection must let that fast-forward push through and refuse direct pushes by people.
- Block force pushes and branch deletion; require linear history.
- Require signed commits on `main`, and publish releases only as signed tags (`git tag -s`); protect `v*` tags with a tag ruleset so they cannot be moved or deleted.
- Settings, Actions, General: default workflow token set to read-only; require approval for workflows from outside collaborators; allow only actions pinned by SHA where the setting is available.
- Enable secret scanning with push protection, Dependabot alerts, and private vulnerability reporting.
