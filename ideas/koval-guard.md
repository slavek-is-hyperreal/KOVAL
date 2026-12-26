# KOVAL Guard: known vulnerabilities in what is built

Design, 2026-12-22. Priority set by the owner. G1 and G2 are in the server since December 2026; what is
there is described in [docs/guard.md](../docs/guard.md). G3, G4 and the form **Allow until** in the panel are not.

## What it does

A build server knows exactly which versions went into a program. KOVAL Guard compares them with
public vulnerability databases at three moments:

1. **Before the build:** a vulnerable dependency stops the build or gives a warning.
2. **After the build:** when a new advisory appears, Guard names the programs that were already
   built with the affected version. A scanner that only runs during a build cannot do this.
3. **On any finished program:** `swarog doctor` reads what the file says about its contents.

It does not say that a program is safe. It knows only published vulnerabilities, only in components
it can identify, and it does not help against stolen passwords or phishing. The wording everywhere is
"no known advisory for the N components that were identified", with the number and kind of those
that were not.

## Rules of the design

- **The list of a user's dependencies never leaves the server.** The database is downloaded whole and
  searched locally.
- **The project cannot weaken the policy.** `koval.toml` comes from the repository that is being
  judged, so it can only make the policy stricter. Exceptions belong to the person who builds
  (request, CLI, panel) or to the administrator.
- **Order of strictness:** the administrator sets a floor, the user and the project may go above it.
- **An old database is not good news.** Every verdict has the date of the database. Under
  `deny`, a database older than the limit (default 3 days) stops the build.
- **Cache hits are judged again** with today's database. The verdict is not part of the cache key.
- **An exception** names one advisory and one package version in one program, has a reason and an end
  date at most 90 days ahead, and is recorded in the provenance. It needs a right of its own (owner's
  decision, 26 Dec 2026): `guard.allow`, which administrators have and root can give to a role; the right to
  build does not include it. Under an administrator's `deny` only one given for everybody counts. A malicious package can
  never be allowed, by anybody.
- **Text from advisories is untrusted input** in the panel, the CLI and logs, as project names are.

## Policy

| Value | Vulnerable, a fixed version exists | Vulnerable, no fix yet |
|---|---|---|
| `off` | not checked | not checked |
| `warn` (default) | builds, warning with the fixed version | builds, warning |
| `deny` | refused, with the fixed version | builds only with an exception |

A verdict is never worded "clean", "safe" or "secure": it says what was identified and compared.

Withdrawn advisories are ignored. Notices such as "unmaintained" only ever warn. A package that a
database lists as malicious is refused under `warn` too.

## What can be identified

| Source | How | Quality |
|---|---|---|
| Rust crates | `Cargo.lock`: name, version, checksum | exact, but it also lists packages this build does not use (other systems, optional features); those are marked, when the resolved graph shows it |
| Git submodules, and the project itself | commit, against the commit ranges in OSV | good where OSV has ranges |
| C and C++ code copied into a repository | file hashes or version macros | poor: reported as "not identified", never as free of known problems |
| Packages of the guest image (libc, compiler runtime) that end up in the program | the image's package list against the Debian data | stage G3 |

## Data

RustSec advisory-db and the OSV export of the `crates.io` and Debian ecosystems. RustSec is CC0-1.0,
except entries imported from GitHub's database, which is CC-BY-4.0 and must be credited; the OSV
page lists the licence of every other source, and each one is checked before it is added. The download has limits on size,
number of files and time, is checked completely before it replaces the old copy, and runs without
the rights of a build. A failed update keeps the old copy with its date.

## Stages

**G1: the check at build time, with the panel.**
- Server: component list per job (new table), local database with updates, matching, policy, verdict in
  the job, the provenance and the log; an error code of its own; `koval plan` shows the verdict without
  building; `POST /build` takes the policy and exceptions.
- CLI: `koval guard check <project>`, `koval guard status` (age of the database), `--json`.
- Panel: a **Guard** column in the build list (found, allowed, none known, parts unknown, refused, not checked; words in [panel-ux.md](panel-ux.md)); in one build the
  list of findings with package, version, fixed version, advisory and date of the database; an
  **Allow until** form (reason and date required).

**G2: watching what was built.**
- After every database update all stored builds are compared again. New findings become alerts, one per
  program (project, package, binary) and advisory, with the affected builds listed inside; an alert closes
  when the newest build for every listed machine and target no longer has the component, or by an exception.
- Webhook event `guard.alert`, signed like the others.
- Panel: a **Guard** screen: a count at the top, alerts by severity, the affected programs, **Build
  again** (same project and options at the newest commit, first as a plan), and for administrators the
  policy floor and the state of the database. This brings the first way to start a build from the panel.
- Users see only their own builds; administrators see all.

**G3: finished files and images.** `swarog doctor` reads the dependency list that `cargo auditable` puts
into a program, and KOVAL adds it to its own Rust builds; the packages of the guest images are checked.

**G4: help with the repair.** An opt-in "newest compatible fixed version" build that changes only
`Cargo.lock`, shown as a difference first; a minimum age for new versions of dependencies, against
packages that were replaced by an attacker.

## Tests

- A small database made for the tests, with fixed, unfixed, withdrawn, malicious and malformed
  entries; version ranges at their edges, pre-releases, several ranges in one advisory.
- A project with a known vulnerable crate is refused, the same project with the fixed one builds.
- `koval.toml` that tries to switch the policy off changes nothing.
- Cache: a build with no known advisory yesterday is reported after the database changes.
- A damaged, oversized or old database; an update interrupted half way.
- The real case of 2026-12-22: `fips204` 0.5.1 and RUSTSEC-2026-0707, found in KOVAL itself.
- Comparison of the findings with `cargo deny` and `osv-scanner` on real lock files.
- Panel: tests against the fake KOVAL and OxiTerm, then by eye in a browser and in an 80x24 terminal.
