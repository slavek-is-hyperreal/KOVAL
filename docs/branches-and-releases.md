# Branches, versions and releases

Owner's decision, 2026-12-21.

## Branches

| Branch | What goes there | Who moves it |
|---|---|---|
| `dev` | continuous work: every merged feature, fix and doc | developers and agents, after their own tests |
| `test` | a state of `dev` proposed for `main` | a developer or agent pushes a commit of `dev` |
| `main` | only commits that passed every required check on `test` | the `promote` workflow, never a person directly |

A push to `test` runs every required workflow (`docs`, `rust`, `supply-chain`, `swarog`,
`doctor-action`, `cacheparams`). When all of them succeeded for that commit (the newest run of each
decides; a missing or unfinished one counts as not passed), `promote` moves `main` to it:
fast-forward only, never a merge commit or a force push. If `main` is not an ancestor of the commit,
nothing moves and a person has to look. `kvm-probe` (informational), `swarog-sde` and `rust-latest`
are not required.

The Firecracker VM tests do not run on GitHub's runners. They and the SWARog tests with Intel SDE run
on the build host before a commit is pushed to `test`, and their results are named in the commit or
merge message. The SDE tests also run on GitHub every night (`swarog-sde`), after the fact.

## Versions

Semantic versioning, `v0.MINOR.PATCH` until KOVAL is declared stable (`v1.0.0`):

- MINOR: new features, or changes that break something (allowed before 1.0; every breaking change
  is written in the release notes);
- PATCH: only bug and security fixes;
- release candidates: `v0.2.0-rc.1`.

| Part | Version |
|---|---|
| Server, `koval` CLI, `koval-client`, panel, `swarog doctor`, provenance (the Cargo workspace) | one shared version, tag `vX.Y.Z` |
| SWARog (the pass plugin, usable without KOVAL) | its own version (`SWAROG_VERSION` in `plugins/swarog/lib/SWARogLower.cpp`), tag `swarog-vX.Y.Z` |
| GitHub Action `action/doctor` | the repository tag, plus a moving major tag `v0`; users should pin by commit SHA |
| Contracts: API JSON (`"schema": N`), hardware profile (KHP vN), rule files (`.automagicon` vN), error codes | their own numbers; a change of a contract is always a new MINOR of the whole, named in the notes |
| Guest images and kernel | the commit they were built from, as today; the release notes list them with checksums |

## When to promote and when to raise the version

Owner's decision, 2026-12-22: no calendar. The coordinating agent decides, after important,
finished changes:

- **`dev` to `test`** when a feature or a group of related fixes is complete, its documentation is
  in the same state, and the tests that need the build host (Intel SDE, microVM) passed. Half-done
  work stays on `dev`. Security fixes go at once.
- **`test` to `main`** is automatic when the required checks pass; nothing is pushed to `main` by hand.
- **MINOR** when `main` has gained something a user would notice, or a contract changed; several
  features that belong together share one version. **PATCH** for fixes alone, without waiting for
  features.
- No version for documentation, refactoring or CI changes alone.
- A tag and a GitHub release still need the owner's approval (see Releases).

## Releases

1. Releases are made only from `main`, and a release (tag) needs the owner's approval.
2. `CHANGELOG.md` in the "Keep a Changelog" style: Added, Changed, Fixed, Security.
3. The version in the code (`Cargo.toml`, `SWAROG_VERSION`) changes in the same commit as the
   CHANGELOG entry.
4. The tag is signed; the GitHub release carries the notes and the checksums of the published files.

First releases (planned; see [roadmap.md](roadmap.md#popular-projects-build-as-they-are) for what comes first): KOVAL `v0.1.0`, SWARog `0.6.0`.

## After `main` moves

Check the website (`site/`: home page, compatibility, roadmap) and the README status against what changed, and run `site/pages/build.py` (`docs.yml` fails when a page is older than its data; after new measurements `site/pages/compat.py` asks for their day, `--date`). For a release write its number into `RELEASE` in `site/pages/frame.py` first: the sentences about the state of the release change. The list `G` and `DATE` in `site/pages/roadmap.py` do not: bring them up to date by hand. Blog posts keep their date and are not rewritten; a correction is added as a dated note.
