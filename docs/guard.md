# KOVAL Guard: known vulnerabilities

Guard compares the parts of every program with public lists of known vulnerabilities, before it is built, and again
whenever the lists change. It knows only what was published, and only parts it can identify. It never says that a
program is safe.

```bash
koval guard check https://github.com/you/project   # compare, build nothing; exit 5 when a build would be refused
koval guard status                                 # how old the lists are, and what the policy is
koval guard alerts                                 # known vulnerabilities in what you built earlier
```

Every build is compared, also one that the cache answers. The verdict stands in `koval build --wait`, `koval job status`,
`koval job list`, `koval plan`, in the panel (the column **Guard**, the facts of a build, the screen **Guard**) and in the
signed statement ([provenance.md](provenance.md)). It is not part of the cache key.

## Policy

| Policy | A part with a known vulnerability | A package listed as malicious | Lists missing, damaged or old |
|---|---|---|---|
| `off` | not compared, also not later | not compared | nothing is said |
| `warn` (default) | the build goes on, with a warning | refused | the build goes on, and it is said |
| `deny` | refused, `KV-G0001` | refused, `KV-G0001` | refused, `KV-G0002`; also when an advisory about a crate, or the version of a crate, cannot be read |

The administrator sets the lowest policy (`KOVAL_GUARD_POLICY` in `/etc/koval/server.env`). A build (`koval build --guard deny`)
a project (`koval.toml`) and a recipe can only be stricter:

```toml
[guard]
policy = "deny"
```

**Parts that only tests use.** A vulnerability in a crate that nothing but the tests of the project use (a dev-dependency, or what only such a
one needs) is a warning also under `deny`, and so is one that cannot be read: `cargo build` leaves it out of the program. It is shown as "only the tests use it"
(`tests_only` in `--json`). Build scripts, procedural macros and their dependencies run during the build and count like all others, and a
malicious package always refuses. Guard reads this from the manifests, without running anything. When they do not make it certain (a
`[patch]`, a workspace inside the workspace, member patterns other than `folder/*`, a `.cargo/config.toml` that changes where crates come from), every crate counts
as an ordinary one.

Notices such as "unmaintained" are shown and never refuse. A dependency from git that has the name and version of an affected
crate is shown as "possibly vulnerable" and does not refuse either: it may have been repaired without a new version.

**The version that is named as the repair** is the lowest repaired one of which the lists say nothing bad. When there is none, the version that ends
a single advisory is still shown with that advisory, and it is said that it does not end all of them. Of a crate the command to copy is
`cargo update -p NAME --precise VERSION`.

## Accepting an advisory for a time

```bash
koval guard allow https://github.com/you/project --advisory RUSTSEC-2026-0707 --part fips204@0.5.1 \
    --until 2027-01-21 --reason "x86_64 only; the advisory says not affected"
koval guard allowed          # what is accepted now; in the panel: Guard, Allowed
koval guard disallow 7       # end it
```

- One advisory (by any of its names), one version of one part, one program (project, and `--package` or `--binary` when you build
  with them), at most 90 days. The reason is kept in the signed statement of every build it covers. Everybody who builds the
  program or asks for its plan reads the reason of one given with `--all`: write nothing internal there.
- **It needs a right of its own, `guard.allow`.** The right to build does not include it, neither here nor inside a build or a plan
  (`KV-G0003`). Administrators have it; root can give it to a role ([roles.md](roles.md)): `guard.allow:own` for one's own builds,
  `guard.allow:all` for everybody's. To end one's own exception needs no such right.
- A last day that is over stays over, also when the clock of the server goes back.
- It holds for your own builds. With `--all` it holds for everybody who builds the program. When the server's own policy is `deny`, only
  one given with `--all` counts.
- **It ends with the right of the person who gave it**: when a sign-in shows that the role is gone, when the account is blocked, when
  root takes the person out of the role file, when the server gets another identity provider, and when a break-glass token is over.
  Alerts open again then, and `koval guard allowed` says for 30 days why it ended. Giving the right back does not bring the exception
  back. A role taken away at the identity provider is seen at the person's next sign-in: to end everything at once, block the account.
- A project cannot accept anything for itself, and a malicious package cannot be accepted by anybody.

## What was built earlier

The server keeps the list of parts of every build and compares all lists again after each change of the data (it notices a new
copy within 20 seconds, without a restart), and those of one program after each finished build of it and each change of an exception for it. An **alert** is one
advisory in one program. It stays open while the data about its part are missing or cannot be read, also when an entry cannot be read that does
not even say what it is about, and while the clock of the server stands more than a day before the date of the data: then nothing is compared at all, and it is done
later. It closes when the newest build for every machine and target no longer has the part, when the advisory
is accepted, or when it is withdrawn. A crate that you replace by your own fork or directory also closes it: of such a part only name and
version are compared, and the build shows it as "possibly vulnerable". A new build does not change copies that are already installed.

Your webhooks get `guard.alert`, once for each comparison that opened alerts ([api.md](api.md#guard)). Builds from before Guard have
no list; `koval guard status` counts them.

**What is kept.** The newest build for every machine and target keeps its list however old it is. The newest is the one that was judged last, whatever the
clock said. A build that a newer one replaced, or that
failed, loses its list and its verdict here after 180 days; the signed statement of the build and the event log keep the verdict. Alerts that are over
are removed after a year.

## What is compared

| Part | How | |
|---|---|---|
| Rust crates of crates.io | `Cargo.lock`, name and version | exact. The lock file also names crates that this build leaves out; they are compared too |
| Rust crates from git, submodules, git sources of `[[fetch]]`, the project itself | the commit | only where an advisory names that very commit |
| Rust crates that lie in the project, among its own crates or in another directory | name and version | shown as "possibly", never refused: a copy may be repaired, and an own crate may bear any name. A copy under another name is not recognised |
| Rust crates from another registry | | listed as not compared |
| C and C++ code copied into a repository, archives of `[[fetch]]` | | listed as not identified |
| libc, the compiler runtime and the compilers of the build images | the Debian source package and its version; Cargo | not part of the verdict on a build: see [What the server itself runs](#what-the-server-itself-runs) |

## What the server itself runs

The build images are Debian systems that KOVAL's administrator made once, and they grow old. The server reads the list of packages in each image and
compares it with Debian's advisories after each change of the data or of an image, and so it does with the Cargo of the Rust image. Whoever may read
the builds of others sees the answer apart from the builds, under **Server** in `koval guard status`.

- **Alert:** a known vulnerability for which Debian has a repair. New images end it ([deployment-firecracker.md](deployment-firecracker.md)). It is told
  once: event log and webhook to administrators (`guard.server_alert`).
- **Only counted:** what Debian lists and has not repaired. A new image changes nothing about it; a fresh one has some hundred of these.
- **Named with their version and not compared:** the kernel of the VMs, Firecracker, the Rust compiler with its LLVM. The data here do not speak of
  them. Look for newer versions yourself.
- Not looked at: the images of plugins, SWARog, and the programs of the host.

It never stops a build. When an image or the data could not be read, or the data do not speak of a package or of a Debian release, the answer says that not
everything was compared, and no alert ends. An image that could not be read is looked at again every minute.

## Where the data come from

[OSV](https://osv.dev) collects the advisories of RustSec, GitHub and others; the server fetches the
[public export](https://google.github.io/osv.dev/data/) of `crates.io` and of `Debian`. The Debian entries are for
what the server itself runs. Entries of RustSec are CC0-1.0, those of GitHub CC-BY-4.0 (credit: GitHub Advisory Database).

`koval-advisories.timer` runs every hour and a minute after the computer starts. It starts `koval-server advisories-update` as the
user `koval-advisories`, who can read neither the settings nor the database nor any build. A request names an ecosystem or a
public entry, never a user, a project or what is built. Only what changed is fetched: the list of changes first, then up to 500
entries one by one, or the whole archive.

A change that the source lists and does not give out is counted (`koval guard status`), and the copy stays as old as the first look at it: after
`KOVAL_GUARD_MAX_AGE_DAYS` its data are old. A first copy has to say what ten old, well-known advisories say.

A new copy is read completely before it replaces the old one. The old copy stays, with its date, when anything goes wrong, and also
when the source looks manipulated: when more than 2 percent of the entries disappear or say nothing any more (counted from the most there ever were), or an entry is older
than the one here. `koval guard status` and the panel show a failed update and old data; `koval guard status` also counts changed entries that the source
lists but does not give out yet.

An entry can also be rewritten so that it still says something, but something harmless: another range of versions, another package. The
entries are not signed, so the trust is https to the bucket of OSV, and two things watch it:

- **Many at once.** When within 30 days more than 3 percent of the entries of crates.io (about 100) come to say less than before, the new copy is not taken.
  Less means: a version, a commit or a package that was affected is not any more, or a vulnerability became a notice. A few such
  corrections each month are usual; `koval guard status` counts them.
- **One that matters here.** The server remembers what the advisories said about the parts of every build, refused builds included. When
  they no longer say it of the very same part, the new data count, and it is told: under **Taken back** in `koval guard status`, and as a number in the panel, for whoever
  may read the builds of others, for 30 days, in the event log and by webhook to administrators (`guard.taken_back`). Read the advisory at its address and compare.

  Of one advisory in one build at most 20 versions of the part are remembered, and of one account at most 5000 findings from builds that did not
  end well (the server's own log says when that is reached). A finished build brings all of its own. What no build here has had for 180 days is
  forgotten.

**What this cannot notice:** a small number of entries rewritten about parts that were never built here (the number is shown, not which), and data that were
already false in the first copy. Entries of Debian are not counted.

Data count as old after
`KOVAL_GUARD_MAX_AGE_DAYS` (3), and when the source has published nothing new for 14 days.

```bash
systemctl status koval-advisories.service      # why the last update failed
sudo systemctl start koval-advisories.service  # try now
sudo -u koval-advisories /usr/local/lib/koval/koval-server advisories-update /srv/koval/advisories --accept-smaller
```

The last line is for an administrator who has looked and knows why the list became much shorter, or why many entries say less.

Without systemd, run `koval-server advisories-update <directory>` every hour by other means and set
`KOVAL_ADVISORIES_DIR=<directory>/current`. The copy needs about 100 MB to download once and 1.5 GB of disk.
