# Panel and CLI: UX design

Design, 2026-12-22. Nothing here is implemented. It is a proposal until [roadmap.md](../docs/roadmap.md)
takes it over. Guard comes first (see [koval-guard.md](koval-guard.md)); the other features are shorter.

**[A]** marks an assumption. There were no user interviews. Package names, programs, dates and counts in
the mock-ups are examples; only `fips204` 0.5.1 / RUSTSEC-2026-0707 is a real case (fixed in 0.5.2).

## 1. Needs

| Who [A] | Asks | How often [A] | Does next |
|---|---|---|---|
| Owner of one old computer | Is anything wrong with what I built? Did my build work? | now and then | one command: update, rebuild, or wait |
| Developer | Why was it refused? Which version fixes it? | around each release | changes the lock file, checks again |
| Administrator | Is the database fresh? What may users allow? | weekly, and on failure | updates, sets the floor, reviews exceptions |
| Auditor | What was in this build, what was known, who allowed what? | rarely | exports JSON and provenance |
| AI agent, CI | Pass or stop, with a reason a program can read | every build | branches on the exit code, fixes, retries |

The first screen answers: **is anything wrong, and what do I do?** It is the build list with one attention
line above it, not a separate dashboard: most days nothing is wrong and the list is what people came for.

## 2. How others do it

| Tool | Take | Avoid | Checked |
|---|---|---|---|
| Dependabot | dismiss with a reason and comment, can reopen | the page read showed no end date for a dismissal | docs page |
| Trivy | ignore entry with `expired_at` and `statement`; `--ignore-unfixed`; can show what was suppressed | an entry without a date lasts for ever | docs page |
| Grype | fail on a chosen severity, ignore rules [A] | - | README only |
| Dependency-Track | states per finding, history of who changed what | five analysis states are more than one person needs [A] | docs page |
| GitHub Actions | the failed step is already open; re-run next to the log | search covers only open steps | docs page |
| Buildkite | styled annotations: the reason sits on the build page | - | docs page |
| k9s | `?` for keys, `/` to filter, `esc` to go back | nothing on screen for a first-time user [A] | docs page |
| lazygit | one-letter actions, undo | keys you must learn first [A] | README only |

Rules taken from this: one alert per program and advisory; group by what fixes it; reason **and** end date for
every exception; allowed findings stay visible; the reason for a refusal is on the build itself; every action
is visible as a labelled control, shortcuts are only an extra.

## 3. Map and priorities

| Priority | Screen or function | Guard stage |
|---|---|---|
| P1 | Attention line and Guard column in the build list | G1/G2 |
| P1 | Refused build; findings of one build | G1 |
| P1 | `koval guard check`, `status`, `--json` | G1 |
| P2 | Alerts grouped by fix; alert detail; check newest commit; allow form | G2 |
| P2 | Policy and database (administrator) | G2 |
| P3 | New build with options and dry run (needed by "Build again") | with G2 |
| P4 | Files of a result; signatures; SWARog report; time test | later |

```
builds --+-- attention line --> Guard alerts --> alert --> check newest commit --> build
         |                          |              +----> allow until
         |                          +--> allowed list; policy and database
         +-- one build --> Guard findings, log, files, signatures, SWARog, time test
         +-- new build --> dry run --> build
```

## 4. Words

One name everywhere: panel, CLI, JSON, webhook, log.

| JSON value | Panel column (EN / PL) | Meaning |
|---|---|---|
| `refused` | refused / odmowa | the policy stopped the build |
| `found` | found N / znalezione N | N open advisories |
| `allowed` | allowed N / dopuszcz. N | only allowed ones are left |
| `none_known` | none known / brak znanych | all parts identified, nothing known |
| `none_known_partial` | none, partly / brak, część? | nothing known, some parts not identified |
| `nothing_identified` | unknown / nieznane | no part identified: nothing was compared |
| `not_checked` | not checked / niesprawdz. | policy off, no database, or built before Guard |

`database.stale: true` adds `old data` / `stare dane` after the value and on top of the screen. Never write
"safe", "secure", "clean" or a green tick. `koval-guard.md` says "clean" for a column value: change it.

- **Severity:** `critical`, `high`, `medium`, `low`, `unrated` ("not rated" / "bez oceny"). A missing rating
  is never "low". Sort: malicious, critical, high, not rated, medium, low.
- **Kind:** `vulnerability`, `malicious`, `notice` (unmaintained: listed on the build, never an alert).
- **One advisory, several names** (RUSTSEC, GHSA, CVE): one canonical id plus `aliases`; an exception or a
  search by any name matches all.
- **Program:** project + package + binary. **Alert:** one per program and advisory, id `GA-` + 8 hex digits
  made from both, so it stays the same after updates. Its builds per machine and target are listed inside.
  It closes when the newest build of **every** listed machine and target no longer has the component.
  (`koval-guard.md` says "per build and advisory": that would repeat one problem for every old build.)
- **The screen groups alerts** by (program, component, version to go to): one row, one action.

## 5. Guard screens

Every screen is 80x24 and uses ASCII words. Keys today: **Tab / Shift-Tab / arrows** move, **Enter** acts,
**PgUp / PgDn** scroll, `q` leaves an SSH session. OxiTerm has no page shortcuts and no Esc (see gaps), so
every action is a focusable control. `>[ x ]<` is the focus ring OxiTerm draws. Focus starts on the first
focusable control of a screen: that is never a destructive one.

In a browser the same cell grid is drawn. Rows and controls can be clicked; addresses get an "Open" button
(`open:`, web only; over SSH the address is text). Addresses are built from the advisory id, never from
advisory text. Advisory titles are untrusted: cleaned, one line, cut, in quotes.

### 5.1 Builds (first screen)

```
+------------------------------------------------------------------------------+
| KOVAL  builds                                                          alice |
|                                                                              |
|>[ Guard: 3 built programs have known advisories. 1 build refused. Open ]<    |
| Advisory database: 22 Dec 06:00. 1 build was not checked.                    |
|                                                                              |
|  STATUS    GUARD         PROJECT               VERSION        WHEN           |
|  failed    refused       example/photo-tool    main           5 min ago      |
|  done      found 2       example/feed-reader   main           1 day ago      |
|  done      found 1       example/backup        v2.1           2 days ago     |
|  done      none, partly  example/llm-runner    4b16c3735895   3 days ago     |
|  done      found 1       example/notes         main           6 days ago     |
|  done      none known    example/clock         v1.0           9 days ago     |
|  done      not checked   example/old-thing     v0.3           40 days ago    |
|                                                                              |
| [ New build ]  [ Guard ]  [ Refresh ]  [ Log out ]                           |
|                                                                              |
| Tab/arrows: move   Enter: open   PgUp/PgDn: scroll                           |
+------------------------------------------------------------------------------+
```

No attention: the line reads `Guard: no open alerts. Database: 22 Dec 06:00.` and is still focusable.
Refused builds count for 7 days [A], then stay only in the list.

### 5.2 Guard: alerts

```
+------------------------------------------------------------------------------+
| KOVAL  Guard                                                           alice |
|                                                                              |
| 3 built programs have known advisories.                                      |
| Database: 22 Dec 06:00.   Policy for new builds: warn.                       |
|                                                                              |
| [ < Builds ]  [ Allowed (0) ]  [ Policy and database ]                       |
|                                                                              |
|  SEVERITY   DO THIS                           PROGRAM              NAMES     |
|> high       update example-xml 2.3.0 > 2.3.4  example/feed-reader  2        <|
|  not rated  update fips204 0.5.1 > 0.5.2      example/backup       1         |
|  medium     no fix yet: example-zip 0.4.0     example/notes        1         |
|                                                                              |
| Only published problems in identified components are found.                  |
| Some parts of 1 program could not be identified.                             |
|                                                                              |
| Tab/arrows: move   Enter: open   PgUp/PgDn: scroll                           |
+------------------------------------------------------------------------------+
```

Enter on a row opens it. One row can hold several alerts (NAMES = how many advisories one update closes).
Administrators get `[ My builds | All builds ]` and an OWNER column in the detail.

### 5.3 One alert

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > example/backup                                          alice |
|                                                                              |
| Update fips204 from 0.5.1 to 0.5.2                                           |
|                                                                              |
|>[ Check newest commit ]<  [ Allow until... ]  [ Advisory ]  [ < Guard ]      |
|                                                                              |
| Advisory:  RUSTSEC-2026-0707              Severity: not rated                |
| Says:      "branches on secret values on some targets"                       |
| Note:      KOVAL did not check whether your target is one of them.           |
| Found by:  Cargo.lock (exact version). Published after this build.           |
|                                                                              |
| Affected builds (newest of each):                                            |
|   20 Dec  v2.1 (a81f0c2)  x86_64  for machine "nas"    fips204 0.5.1         |
|                                                                              |
| A new build does not change copies that are already installed.               |
| https://rustsec.org/advisories/RUSTSEC-2026-0707.html                        |
+------------------------------------------------------------------------------+
```

### 5.4 Check the newest commit

"Build again" is not the first action: if the lock file still has the old version, a rebuild reproduces the
problem. First comes a plan (`POST /plan`), which builds nothing.

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > example/backup > check                                  alice |
|                                                                              |
| Version to check: [ main                         ]                           |
|                                                                              |
| NOT FIXED THERE. main (9d21e07) still has fips204 0.5.1.                     |
| Nothing was built.                                                           |
|                                                                              |
| What to do, in the project:                                                  |
|     cargo update -p fips204 --precise 0.5.2                                  |
| then commit Cargo.lock, push, and check again.                               |
|                                                                              |
|>[ Check again ]<  [ Allow until... ]  [ Build it anyway ]  [ < Back ]        |
|                                                                              |
| The last build used the tag v2.1. A tag does not move, so this checks main.  |
+------------------------------------------------------------------------------+
```

| Result | Lines that replace the middle part | First control |
|---|---|---|
| running | `Checking main... this can take up to 2 minutes. Nothing is built.` | `[ Stop waiting ]` |
| fixed there | `FIXED THERE. main (9d21e07) has fips204 0.5.2.` | `[ Build main ]` |
| not fixed there | as above | `[ Check again ]` |
| no fix published | `NO FIX YET for example-zip 0.4.0. Waiting or allowing are the choices.` | `[ Allow until... ]` |
| fetch too slow (504) | `The check took too long. Nothing changed. Try again.` | `[ Check again ]` |
| busy (429) | `The server is busy with another check. Try again in 30 s.` | `[ Check again ]` |
| would fail | `This version would not build: KV-B0001 <first line>.` | `[ Check again ]` |
| no stored options | `KOVAL did not keep the options of this old build. Check them.` | `[ Open new build ]` |

### 5.5 Allow until

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > example/backup > allow                                  alice |
|                                                                              |
| Allow RUSTSEC-2026-0707 for fips204 0.5.1 in this program, until a date.     |
| This fixes nothing. The program stays as it is.                              |
|                                                                              |
| Why (required, kept with later builds):                                      |
| [ x86_64 release build; advisory says not affected                        ]  |
|                                                                              |
| Ends after:  [ 7 days ]  [*30 days*]  [ 90 days ]                            |
| or date:     [ 2027-01-21 ]                                                  |
|                                                                              |
| Ends 21 January 2027. Then the alert opens again.                            |
|                                                                              |
| [ < Back ]   [ Allow until 21 Jan 2027 ]                                     |
+------------------------------------------------------------------------------+
```

- Scope: one advisory (with its aliases), one package **and version**, one program. A new version or a new
  advisory is not covered. Owner of the exception: the requester.
- Reason: required, 10 to 200 characters. End date: required, at most 90 days ahead [A].
- Who: the person who builds, for their own programs. Under an administrator's `deny` floor only the
  administrator (proposal, owner decision). Malicious: nobody.
- At the end date the alert opens again and the next build is judged without it. 7 days before, the row
  says `allowed, ends in 7 days`. Removing an exception needs a second Enter.
- Form errors: `Write why (at least 10 characters).` / `Pick an end date.` /
  `The date must be after today and at most 90 days ahead.`

### 5.6 A refused build

```
+------------------------------------------------------------------------------+
| KOVAL  build 7c1e9a04                                                  alice |
|                                                                              |
| failed   example/photo-tool   main                                           |
|                                                                              |
| REFUSED BY GUARD. Nothing was built.                              KV-P0002   |
|                                                                              |
| MALICIOUS PACKAGE   example-logger 1.0.3            EXAMPLE-2026-0001        |
|                                                                              |
| What to do: remove the package from the project.                             |
| If an older build had it, check the machine where that program ran:          |
| the harm may already be done.                                                |
|                                                                              |
| A malicious package cannot be allowed.                                       |
|                                                                              |
|>[ Older builds of this project ]<  [ Advisory ]  [ < Builds ]                |
+------------------------------------------------------------------------------+
```

For a vulnerability under `deny` the middle part is
`VULNERABLE, refused by policy (deny). fips204 0.5.1, fixed in 0.5.2.`, then the command to update, then
`[ Allow until... ]` (if the user may) or `Only an administrator can allow this.`
Old database under `deny`: `REFUSED: the advisory database is 5 days old (limit 3). KV-P0003`.

### 5.7 Guard findings of one build

```
+------------------------------------------------------------------------------+
| KOVAL  build 1a8c6b3d                                                  alice |
|                                                                              |
| done     example/llm-runner   4b16c3735895                                   |
|                                                                              |
| GUARD: no known advisory in the 42 components identified.                    |
|        3 parts were NOT identified. Database of 21 December.                 |
|                                                                              |
| Not identified (they were not compared with anything):                       |
|   third_party/json     C++ code copied into the repository                   |
|   third_party/httplib  C++ code copied into the repository                   |
|   vendor/ggml          C code copied into the repository                     |
|                                                                              |
| [ Components (42) ]  [ Log ]  [ Files ]  [ < Builds ]                        |
+------------------------------------------------------------------------------+
```

With findings, the block is the same list as 5.3, warnings above the log: the build succeeded and says
`done`, with `GUARD: 1 known advisory (not rated). The program was built.`

### 5.8 Policy and database (administrator)

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > policy and database                             admin: root   |
|                                                                              |
| Least strict policy anyone may use:   [ off ]  [*warn*]  [ deny ]            |
| Under deny, stop builds when the database is older than [ 3 ] days.          |
|                                                                              |
| Database                     date             state                          |
|   RustSec                    22 Dec 06:00     in use                         |
|   OSV, crates.io             22 Dec 06:00     in use                         |
|   OSV, Debian                -                not used yet                   |
|                                                                              |
| LAST UPDATE FAILED 22 Dec 12:00: network. The older copy is in use.          |
|                                                                              |
|>[ Update now ]<  [ Save policy ]  [ < Guard ]                                |
|                                                                              |
| With deny: a vulnerable build is refused. You grant the exceptions.          |
+------------------------------------------------------------------------------+
```

Others see the same facts and no controls: `Only an administrator can change this.`
Saving a stricter floor asks once more and says how many open alerts exist.

### 5.9 No database

```
+------------------------------------------------------------------------------+
| KOVAL  Guard                                                           alice |
|                                                                              |
| NOT CHECKED. This server has no advisory database yet.                       |
|                                                                              |
| This is neither good nor bad news: nothing was compared.                     |
| Builds still run (policy: warn) and are marked "not checked".                |
|                                                                              |
| Ask an administrator to run:   koval guard update                            |
|                                                                              |
|>[ Try again ]<  [ < Builds ]                                                 |
+------------------------------------------------------------------------------+
```

### 5.10 All other states

| State | What the screen says (replaces the line or list) | Control |
|---|---|---|
| loading | `Loading...` (never "0 alerts" before the answer) | - |
| no builds | `No builds yet. Start one: New build.` | `[ New build ]` |
| builds, no alerts, all identified | `No known advisory in the identified components of 4 programs.` + database date | `[ < Builds ]` |
| no alerts, some parts not identified | the line above + `3 parts in 1 program were not identified.` | `[ Show them ]` |
| old database | `OLD DATA: database of 14 Dec (8 days). Newer problems are not listed.` | `[ Update now ]` (admin) |
| update failed | `Last update failed. Using the database of 20 Dec.` | admin screen |
| server has no Guard | no column, no Guard button; on the Guard address: `This server has no Guard. Ask the administrator to update KOVAL.` | `[ < Builds ]` |
| no `koval-build` role | `You can look, not build or allow. Role needed: koval-build.` instead of the action controls | `[ < Back ]` |
| alert of another user, or gone | `Not found. It may be closed or not yours.` (same text for both) | `[ < Guard ]` |
| rate limited | `Too many requests; the panel tries again in a moment.` | - |
| server unreachable | `Cannot reach KOVAL. Shown: what was loaded at 14:02.` | `[ Try again ]` |
| advisory withdrawn | alert closes; in history: `withdrawn by its source on 23 Dec` | - |
| session ended | the login screen with the reason | `[ Log in ]` |

Keyboard path, login to fix: Enter (attention line) - Enter (first row) - Enter (check newest commit) -
Enter (build). Back is always the last control of the row: Shift-Tab from the first one reaches it.

## 6. CLI

Conventions of [cli.md](../docs/cli.md) stay: `--json` with `schema` and `type`, no prompts, no colour when
not a terminal, `koval schema`, `koval explain`. New commands:

| Command | Does |
|---|---|
| `koval guard alerts [--all] [--fail-on found]` | open alerts, grouped by fix |
| `koval guard show <GA-id>` | one alert |
| `koval guard check <project> [--ref R] [--profile F] [--fail-on found\|partial\|stale]` | verdict without building |
| `koval guard findings <job_id>` | findings of one build |
| `koval guard allow <advisory> --project U --package N@V --until DATE --reason T` | add an exception |
| `koval guard exceptions [list \| remove <id>]` | see and remove them |
| `koval guard status` | database, policy, whether Guard exists |
| `koval guard update`, `koval guard policy set <off\|warn\|deny> [--max-age D]` | administrator |
| `koval build <project> [--ref R] --profile F [--guard warn\|deny] [--wait]` | new: there is no general build command today |
| `koval build --again <job_id> [--ref R] [--plan]` | same options and machine |

### Human output

```
$ koval guard alerts
3 built programs have known advisories. Database: 22 Dec 06:00.

SEVERITY   DO THIS                           PROGRAM              ALERT
high       update example-xml 2.3.0 > 2.3.4  example/feed-reader  GA-0b41d2aa +1
not rated  update fips204 0.5.1 > 0.5.2      example/backup       GA-7f3a9c10
medium     no fix yet: example-zip 0.4.0     example/notes        GA-c2e88f01

Next: koval guard show GA-0b41d2aa
```

```
$ koval guard check https://example.org/team/llm-runner.git
No known advisory in the 42 components identified (commit 4b16c3735895).
3 parts were NOT identified. Database of 21 December.
Nothing was built. Policy: warn.
```

```
$ koval guard allow RUSTSEC-2026-0707 --project https://example.org/team/backup.git \
    --package fips204@0.5.1 --until 2027-01-21 --reason "x86_64 release build only"
Allowed until 2027-01-21 (exception 12). This fixes nothing.
```

A refused `job wait` prints `error[KV-P0002]: refused by Guard: <package> <version> (<advisory>)` and
`next: koval guard findings <job>`.

### Agent output

```json
{"schema":1,"type":"guard_alerts",
 "database":{"updated_at":"2026-12-22T06:00:00Z","stale":false},
 "programs_affected":3,
 "alerts":[{"id":"GA-7f3a9c10","state":"open","kind":"vulnerability","severity":"unrated",
   "advisory":"RUSTSEC-2026-0707","aliases":[],
   "program":{"project":"https://example.org/team/backup.git","package":"backup","binary":null},
   "component":{"ecosystem":"crates.io","name":"fips204","version":"0.5.1","found_by":"cargo_lock"},
   "fix":{"action":"update","versions":["0.5.2"]},
   "published_after_build":true,
   "builds":[{"job":"1a8c...","commit":"a81f0c2...","target":null,"machine":"nas"}]}]}
```

```json
{"schema":1,"type":"guard_check","verdict":"none_known_partial","would_refuse":false,"policy":"warn",
 "commit":"4b16c373...","database":{"updated_at":"2026-12-21T06:00:00Z","stale":false},
 "components":{"identified":42,"not_identified":[{"path":"vendor/ggml","why":"copied_c_code"}]},
 "findings":[]}
```

```json
{"schema":1,"type":"error","code":"KV-P0002","message":"refused by Guard: ...",
 "details":{"job":"7c1e...","findings":[{"advisory":"EXAMPLE-2026-0001","kind":"malicious"}],
   "next":["koval guard findings 7c1e..."]}}
```

`fix.action` is `update`, `remove` (malicious) or `wait` (no fix published). Alerts and findings use the same
field names; the webhook `guard.alert` carries one element of `alerts`.

### Exit codes and error codes

| Case | Exit | Code |
|---|---|---|
| checked, policy does not refuse (also: findings under `warn`) | 0 | - |
| `guard alerts` with open alerts (a listing) | 0 | - |
| `--fail-on` matched | 5 | KV-P0005 `guard_fail_on` |
| refused: vulnerable or malicious | 5 | KV-P0002 `guard_refused` |
| refused under `deny`: database missing or too old | 5 | KV-P0003 `guard_database_unusable` |
| exception not allowed for this advisory or policy | 5 | KV-P0004 `guard_exception_refused` |
| exception without reason or with a bad date | 2 | KV-U0004 |
| role missing | 6 | KV-A0003 |
| unknown alert or build | 7 | KV-N0001 |
| server without Guard | 2 | KV-U0003 |

**A change from today:** a job refused by Guard ends `failed`, and `job wait` / `job log --follow` would give
exit 1. They must give **5** with KV-P0002/P0003, so the job status needs an `error_code` field. `plan` must
also answer 200 with a `guard` block (`would_refuse: true`) rather than only an error; `guard check` exits 5
then and still prints the whole `guard_check` document.

## 7. API for the implementer

| Screen or command | Call | New | Must carry |
|---|---|---|---|
| all | `GET /whoami` | fields | `scopes` (read/build/admin), `features: ["guard"]`. Today only `is_admin`: the panel cannot tell read from build |
| builds | `GET /jobs` | fields | per job `guard {verdict, found, allowed, not_identified, db_date}`, `package`, `binary`, `target`. One call, never one per row (limit 20 requests per 60 s) |
| attention line | `GET /guard/summary` | yes | programs affected, refused in 7 days, not checked, database date, stale, last update error, policy |
| alerts | `GET /guard/alerts[?all=true&state=]` | yes | alerts as in the JSON above; paged |
| alert | `GET /guard/alerts/{id}` | yes | plus title, address id, allowed actions for this caller |
| one build | `GET /build/{id}/guard` | yes | components (count, not identified), findings, database date at build and today |
| one build beyond the last 50 | `GET /build/{id}` | yes | the job summary. `/build/{id}/status` has no project, and the panel opens only builds of its list |
| status, wait | `GET /build/{id}/status` | fields | `error_code` |
| check newest | `POST /build/{id}/rebuild?dry_run=true` `{git_ref}` | yes | a `build_plan` with `guard` |
| build again | `POST /build/{id}/rebuild` | yes | new job id |
| new build dry run | `POST /plan` | fields | `guard` block; the panel does not use it yet |
| allow | `POST`, `GET`, `DELETE /guard/exceptions` | yes | advisory, package, version, program, until, reason, who, when |
| policy | `GET`/`PUT /guard/policy` | yes | floor, max database age; audit who and when |
| database | `GET /guard/db`, `POST /guard/db/update` | yes | per source date, state, last error; update is asynchronous |
| webhook | event `guard.alert` | yes | one alert, signed like other events |

**Server facts Guard needs that are missing today** (read in the source):

1. The `jobs` table keeps the hardware profile and CMake arguments, **not** `package`, `binary`, `target`,
   features or the Guard policy of the request. "Build again" needs the whole request stored from G1 on.
2. A machine has no name. Store an optional name with the profile; until then show CPU and probe date.
3. `git_ref` that is a tag or commit does not move: the check screen lets the user change it.
4. Components are stored per job, so G2 can judge old builds again. Builds made before G1 are
   `not_checked` and must be counted in the summary.
5. `POST /build` with `guard` and exceptions: exceptions belong to the request; `koval.toml` only tightens.

## 8. Shorter designs

### 8.1 New build with options and dry run

```
+------------------------------------------------------------------------------+
| KOVAL  new build                                                       alice |
|                                                                              |
| Project  [ https://example.org/team/backup.git                        ]      |
| Version  [ main                 ]                                            |
| Machine  [ nas: x86_64, measured 12 Dec ]   [ Another machine... ]           |
|                                                                              |
| Package  [            ]  Program [            ]  Target [ as machine   ]     |
| Guard    [*warn*]  [ deny ]        (the server allows warn or stricter)      |
|                                                                              |
|>[ Show what will happen ]<  [ < Builds ]                                     |
|                                                                              |
| ------ after "Show what will happen" (nothing has been built) ------         |
| main = 9d21e07   Rust   6 flags   cache: not there, will compile             |
| Guard: found 1 (fips204 0.5.1, update to 0.5.2). Policy warn: builds.        |
|                                                                              |
| [ Build ]  [ All flags and why ]  [ Change ]                                 |
+------------------------------------------------------------------------------+
```

- The panel cannot measure a machine. Machine = a profile from an earlier build, or one command to run there
  (`Another machine...` shows it). OxiUI has no file upload.
- Probe levels (a few seconds / about 30 s / at most 5 min) belong to CACHEPARAMS CP4, not built yet:
  `koval probe --level quick|normal|full` [A: the name]. The machine line then says level and date; offering
  to measure longer is a sentence, never a blocker.
- Guard can only be made stricter than the floor. Errors stay next to the field; typed values stay.
- CLI: `koval plan` (exists) and `koval build` (new), same fields.

### 8.2 Files of a result

```
+------------------------------------------------------------------------------+
| KOVAL  build 1a8c6b3d > files                                                |
|                                                                              |
| FILE                      KIND       SIZE                                    |
| bin/llama-cli             program    2.1 MB                                  |
| lib/libggml.so            library    1.4 MB                                  |
| lib/libllama.so           library    3.0 MB                                  |
|                                                                              |
| One download with all of them:  koval job fetch 1a8c6b3d                     |
|>[ Download ]<  (browser only)   [ Signatures ]  [ < Build ]                  |
+------------------------------------------------------------------------------+
```

Needs `GET /build/{id}/files` (name, kind, size, digest) and `koval job fetch <id> [--out DIR]` (new). Today
there is only the whole `.tar.gz`. Over SSH the screen shows the command; no transfer through the terminal.
Build not done: `No files: this build did not finish.` Archive gone: `The archive is no longer on the server.`

### 8.3 Signatures

```
+------------------------------------------------------------------------------+
| KOVAL  build 1a8c6b3d > signatures                                           |
|                                                                              |
| SIGNED by this server: ML-DSA-87 and SLH-DSA-SHA2-256s.                      |
|                                                                              |
| This screen cannot check the file for you: the server would be judging       |
| itself. Check it on your computer, with keys you saved earlier:              |
|                                                                              |
|     koval verify output.tar.gz --job 1a8c6b3d                                |
|                                                                              |
|>[ Keys of this server ]<  [ < Build ]                                        |
+------------------------------------------------------------------------------+
```

Never write "verified" in the panel. Unsigned: `NOT SIGNED. The server had no signing keys for this build.`
CLI: `koval verify` exists and needs no change.

### 8.4 SWARog report and time test

```
+------------------------------------------------------------------------------+
| KOVAL  build 1a8c6b3d > SWARog and time test                                 |
|                                                                              |
| SWARog: used. Reason: the plain build needed AVX2, "nas" has only AVX.       |
| Instructions the machine cannot run:  before 214, after 0 unproven.          |
|   bin/llama-cli   0 unproven   12 behind a CPU test                          |
| [ Where ]                                                                    |
|                                                                              |
| TIME TEST: FAILS LATER. Passes today, fails with the clock in 2038.          |
|   now          pass                                                          |
|   2038-01-19   FAIL (exit 1)                                                 |
|   2050-06-01   FAIL (signal 11)                                              |
| [ Log of these runs ]  [ < Build ]                                           |
+------------------------------------------------------------------------------+
```

All from `build_metadata` (`GET /build/{id}/status`). Say "unproven", as the data does. The numbers come from
the server's scan; time test results are what the build VM reported, and the browser view says so. No SWARog
on this build: `SWARog: not used (<reason>).` No `[time_travel]`: the block is left out. Verdicts:
`PASSES`, `FAILS LATER`, `FAILS NOW TOO`, `COULD NOT RUN HERE`. CLI: `koval job status --json` has it all;
add a short human block.

## 9. Interface texts

Counts in Polish take three forms (1; 2-4; 5 and more): `1 program ma`, `2 programy mają`, `5 programów ma`.
The server sends numbers; the panel picks the form.

| Key | English | Polish |
|---|---|---|
| attention | N built programs have known advisories. Open | N gotowe programy mają znane ogłoszenia. Otwórz |
| no alerts | Guard: no open alerts. | Guard: brak otwartych alertów. |
| partial | No known advisory in the N components identified. M parts were not identified. | Brak znanych ogłoszeń dla N rozpoznanych składników. M części nie rozpoznano. |
| nothing | No component was identified. Nothing was compared. | Nie rozpoznano żadnego składnika. Niczego nie porównano. |
| old | OLD DATA: database of DATE. | STARE DANE: baza z DATE. |
| not checked | NOT CHECKED. | NIESPRAWDZONE. |
| update | update X A to B | popraw X z A na B |
| no fix | no fix yet | brak poprawki |
| check | Check newest commit | Sprawdź najnowszą wersję |
| fixed | FIXED THERE | TAM POPRAWIONE |
| not fixed | NOT FIXED THERE | TAM NIEPOPRAWIONE |
| again | Build again | Zbuduj ponownie |
| anyway | Build it anyway | Zbuduj mimo to |
| allow | Allow until... | Dopuść do... |
| why | Why (required, kept with later builds) | Dlaczego (wymagane, zapisane przy kolejnych budowaniach) |
| fixes nothing | This fixes nothing. | To niczego nie naprawia. |
| refused | REFUSED BY GUARD. Nothing was built. | ODMOWA GUARDA. Nic nie zostało zbudowane. |
| malicious | A malicious package cannot be allowed. | Złośliwego pakietu nie można dopuścić. |
| copies | A new build does not change copies already installed. | Nowe budowanie nie zmienia kopii już zainstalowanych. |
| no right | Only an administrator can change this. | Tylko administrator może to zmienić. |
| severity | critical, high, medium, low, not rated | krytyczna, wysoka, średnia, niska, bez oceny |

CLI output and error messages stay English.

## 10. Gaps in OxiUI

Read in the public OxiTerm repository on 2026-12-22 (`main` ca74cce, `dev` 92394fb); not run.

1. `<table>` (used by the panel today) is documented on `dev`, not on `main`.
2. No page key bindings, no Esc, no letter shortcuts, no key help. `q` quits an SSH session when no input has
   the focus: with a form on screen that is one Tab away from losing typed text.
3. No way to choose the initially focused control.
4. No radio, checkbox, select or date field: built from buttons with `*marks*` and a text input.
5. No multi-line input (the reason is one line).
6. No links in a terminal (`open:` is web only) and no clipboard action found: commands and addresses must
   be selected by hand.
7. No file upload (hardware profile) and no download from a page.
8. Borders and the scrollbar are drawn with Unicode; how they look without it was not checked. Design: no
   information in borders.
9. Severity colour works for table cells through data classes; plain `<text>` needs one `bind-show` per value.
10. U.PatchOps (append to lists) is planned: tables are re-sent whole. At most 1000 rows: page the alerts.
11. A cell grid on a 390 px phone browser: not checked. Test before calling the panel usable on a phone.

Also in KOVAL's panel: the empty list says `Start one with: koval build`, a command that does not exist.

## 11. Questions for a real user

1. When did you last learn that a program you run had a known problem, and what did you do then?
2. Looking at the first screen: what do you think you should do now?
3. What does "no known advisory, 3 parts not identified" mean to you? Would you install that program?
4. You cannot update today. Who should be able to silence the warning, and for how long?
5. Where would you want to hear about a new problem: the panel, a message, your CI, or nowhere until you build?
