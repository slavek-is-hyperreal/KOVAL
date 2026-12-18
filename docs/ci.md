# Continuous integration

GitHub Actions workflows live in `.github/workflows/`. All run on push to `dev` and on pull requests to `main`, use `permissions: contents: read`, need no secrets, and pin every third-party action by full commit SHA (the version is in a trailing comment). Downloaded tools (LLVM tarballs, gitleaks) are verified against a pinned sha256.

| Workflow | Jobs | What it does |
|---|---|---|
| `rust.yml` | `fmt`, `clippy-test` | `cargo fmt --all --check` (non-blocking, see below); `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace`. Firecracker and network tests skip unless `KOVAL_TEST_FC` / `KOVAL_TEST_NETWORK` are set. |
| `swarog.yml` | `plugin` (LLVM 18, 19, 23) | Builds the SWARog plugin and runs `ctest` without Intel SDE (SDE-dependent checks skip). 18: Ubuntu 24.04 packages (18.1.3). 19.1.7 and 23.1.8: official release tarballs, sha256 pinned in the matrix. |
| `supply-chain.yml` | `cargo-deny`, `local-paths`, `secrets` | cargo-deny (`deny.toml`: advisories, licenses, bans, sources); `scripts/check-local-paths.sh` rejects machine-specific paths in tracked files (placeholders such as `/home/developer/` are allowed); gitleaks over the full history. |
| `docs.yml` | `links` | `scripts/check-md-links.py`: offline check of relative Markdown links. |
| `kvm-probe.yml` | `probe` | Reports in the job summary whether `/dev/kvm` exists on the hosted runner. No Firecracker tests run. |

## Known state

- The tree is not rustfmt-clean, so the `fmt` job has `continue-on-error: true`. Format in a separate, dedicated commit, then remove that line.
- `Cargo.lock` is git-ignored, so CI resolves dependencies fresh on each run. Committing it would make builds and `cargo deny` reproducible.
- `deny.toml` allows MIT, Apache-2.0 (also `WITH LLVM-exception`), BSD-2/3-Clause, ISC, Zlib, NCSA, UPL-1.0, Unicode-3.0 and Unicode-DFS-2016. `webpki-roots` is licensed `CDLA-Permissive-2.0`, which is not on that list and was deliberately not added: the license check fails until the owner decides to allow it or drop the dependency.
- The workspace crates declare `license = "MIT"` (matching `LICENSE`) so that cargo-deny can classify them.

## Local equivalents

```bash
scripts/check-local-paths.sh
python3 -I scripts/check-md-links.py
cargo deny check          # needs cargo-deny
```

## Recommended branch protection for `main`

- Changes only through pull requests; no direct pushes, including by admins.
- Required status checks (must pass, branch up to date): `clippy-test`, `plugin (18)`, `plugin (19)`, `plugin (23)`, `cargo-deny`, `local-paths`, `secrets`, `links`. Do not require `fmt` until the tree is formatted, and do not require `probe`.
- At least one approving review, from the owner (CODEOWNERS); dismiss stale approvals on new commits; require conversation resolution.
- Block force pushes and branch deletion; require linear history.
- Require signed commits on `main`, and publish releases only as signed tags (`git tag -s`); protect `v*` tags with a tag ruleset so they cannot be moved or deleted.
- Settings, Actions, General: default workflow token set to read-only; require approval for workflows from outside collaborators; allow only actions pinned by SHA where the setting is available.
- Enable secret scanning with push protection, Dependabot alerts, and private vulnerability reporting.
