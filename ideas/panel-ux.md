# Panel (GUI) and CLI: UX design

> Built since, in part: webhooks and API tokens in the panel, and `koval build` ([docs/panel.md](../docs/panel.md), [docs/cli.md](../docs/cli.md)).

Design, 2026-12-22. Nothing here is implemented. It is a proposal until [roadmap.md](../docs/roadmap.md)
takes it over. Guard comes first (see [koval-guard.md](koval-guard.md)); the other features are shorter.

**Names.** **GUI** is the panel, in both of its appearances: graphical (browser, native window) and in a
terminal (over SSH); it is one page drawn by OxiUI (formerly OxiTerm). **CLI** is the commands for people.
**CLI for agents** is the same commands with `--json`. The panel in a terminal is not a CLI.
Sections 5 and 8 draw the terminal appearance; section 12 is the graphical one.

## Decisions of the owner (2026-12-22)

1. The first screen is the build list with one attention line, not a separate dashboard.
2. One alert per program and advisory, not per build.
3. Exceptions last at most 90 days; the builder grants them for their own programs, only the administrator
   under `deny`.
4. A malicious package can never be allowed.

**[A]** marks an assumption. There were no user interviews. Package names, programs, dates and counts in
the mock-ups are examples; only `fips204` 0.5.1 / RUSTSEC-2026-0707 is a real case (title, alias, severity
low and fixed version 0.5.2 read on rustsec.org).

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
| `found` | found N / 1 luka, 2 luki, 5 luk | N open advisories |
| `allowed` | allowed N / dopuszcz. N | only allowed ones are left |
| `none_known` | none known / brak znanych | all parts identified, nothing known |
| `none_known_partial` | N unknown / N nieznane | nothing known, but N parts not identified |
| `nothing_identified` | all unknown / same nieznane | no part identified: nothing was compared |
| `not_checked` | not checked / niesprawdz. | policy off, no database, or built before Guard |

`database.stale: true` adds `old data` / `stare dane` after the value and on top of the screen. Never write
"safe", "secure", "clean" or a green tick. 

- **Severity:** `critical`, `high`, `medium`, `low`, `unrated` ("not rated" / "bez oceny"). A missing rating
  is never "low". Sort: malicious, critical, high, not rated, medium, low.
- **Kind:** `vulnerability`, `malicious`, `notice` (unmaintained: listed on the build, never an alert).
- **One advisory, several names** (RUSTSEC, GHSA, CVE): one canonical id plus `aliases`; an exception or a
  search by any name matches all.
- **Program:** project + package + binary. **Alert:** one per program and advisory, id `GA-` + 8 hex digits
  made from both, so it stays the same after updates. Its builds per machine and target are listed inside.
  It closes when the newest build of **every** listed machine and target no longer has the component.
  (Never per build: that would repeat one problem for every old build.)
- **The screen groups alerts** by (program, component, version to go to): one row, one action.

## 5. Guard screens

Every screen is 80x24 and uses ASCII words. **OxiUI takes keyboard and mouse in all three places**
(terminal with SGR mouse, browser, native window), and touch on a phone. Every function must work completely
by keyboard alone and completely by mouse or touch alone; nothing may need hover.

- **Keyboard:** Tab / Shift-Tab / arrows move, Enter acts, Space and `b` scroll when no input has the focus,
  `q` leaves an SSH session. There are no page shortcuts and no Esc, so every action is a focusable control.
  PgUp / PgDn scroll in a browser (tried); over SSH they are not read (see gaps).
- **Mouse:** click acts, the wheel scrolls, hover only highlights. **A click target is a whole row or a whole
  button** (border and padding included), never just its words.
- **Focus** is the `>[ x ]<` ring OxiTerm draws; **hover** changes the border or background. Focus should start
  on the first control in document order, so that order is chosen: the safest useful thing first. **Today
  OxiUI does this only on the first load**: after a page change the focus stays on the element with the same
  internal number, if the new page has one, and can land anywhere (12.6).
- **A terminal without a mouse** (old terminals, archaic levels A3 to A5, or mouse reporting switched off in
  tmux and the like [A]): nothing is lost, the keyboard does everything.
- **Selecting text:** while the panel asks for mouse events, dragging selects nothing in most terminals;
  holding Shift while dragging does [A]. Screens with a command to copy say so: `Shift+drag to copy`.

In a browser without `?gui=1` the same cell grid is drawn; next to an address the browser
also shows `[ Open advisory ]` (`open:`, `bind-show="_is_web=true"`); over SSH the address is text. Addresses are built from the advisory id, never from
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
|  done      3 unknown     example/llm-runner    4b16c3735895   3 days ago     |
|  done      found 1       example/notes         main           6 days ago     |
|  done      none known    example/clock         v1.0           9 days ago     |
|  done      not checked   example/old-thing     v0.3           40 days ago    |
|                                                                              |
| [ New build ]  [ Guard ]  [ Refresh ]  [ Log out ]                           |
|                                                                              |
| Click or Enter: open   Tab/arrows: move   Wheel or Space: scroll             |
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
|  SEVERITY   DO THIS                           PROGRAM              ADVISORIES|
|> high       update example-xml 2.3.0 > 2.3.4  example/feed-reader  2        <|
|  not rated  no fix yet: example-zip 0.4.0     example/notes        1         |
|  low        update fips204 0.5.1 > 0.5.2      example/backup       1         |
|                                                                              |
| [ Allowed (1) ]  [ Policy and database ]  [ < Builds ]                       |
|                                                                              |
| Only published problems in identified components are found.                  |
| Some parts of 1 program could not be identified.                             |
+------------------------------------------------------------------------------+
```

Enter on a row opens it. One row can hold several alerts (ADVISORIES = how many one update closes).
Administrators get `[ My builds | All builds ]` below the table and an owner line in the detail. The
rows come first, so Enter on arrival opens the most serious one.

### 5.3 One alert

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > example/backup                        GA-7f3a9c10       alice |
|                                                                              |
| Update fips204 from 0.5.1 to 0.5.2                                           |
|                                                                              |
|>[ Check newest commit ]<  [ Allow until... ]  [ < Guard ]                    |
|                                                                              |
| Advisory:  RUSTSEC-2026-0707 (GHSA-p9j3-gfcv-m6fg)     Severity: low         |
| Says:      "fips204: Compiler-introduced branches on secret coefficients     |
|             on some targets"                                                 |
| Note:      KOVAL does not check whether your target is one of them.          |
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
| NOT FIXED THERE. main (9d21e07) still has fips204 0.5.1.                     |
| Nothing was built.                                                           |
|                                                                              |
|>[ Check again ]<  [ Allow until... ]  [ Build it anyway ]  [ < Back ]        |
|                                                                              |
| What to do, in the project:                                                  |
|     cargo update -p fips204 --precise 0.5.2                                  |
| then commit Cargo.lock, push, and check again.                               |
|                                                                              |
| Version to check: [ main                         ]                           |
| The last build used the tag v2.1. A tag does not move, so this checks main.  |
+------------------------------------------------------------------------------+
```

The controls stay above the version input, so focus lands on them.

| Result | English (replaces the middle part) | Polish | First control |
|---|---|---|---|
| running | `Checking main... up to 2 minutes. Nothing is built.` | `Sprawdzam main... do 2 minut. Nic nie jest budowane.` | `[ Stop waiting ]` |
| fixed there | `FIXED THERE. main (9d21e07) has fips204 0.5.2.` | `TAM POPRAWIONE. main (9d21e07) ma fips204 0.5.2.` | `[ Build main ]` |
| not fixed there | as above | jak wyżej | `[ Check again ]` |
| no fix published | `NO FIX YET for example-zip 0.4.0. Wait, or allow.` | `BRAK POPRAWKI dla example-zip 0.4.0. Czekaj albo dopuść.` | `[ Allow until... ]` |
| too slow (504) | `The check took too long. Nothing changed.` | `Sprawdzanie trwało za długo. Nic się nie zmieniło.` | `[ Check again ]` |
| busy (429) | `The server is busy. Try again in 30 s.` | `Serwer jest zajęty. Spróbuj za 30 s.` | `[ Check again ]` |
| would fail | `This version would not build: KV-B0001 <line>.` | `Ta wersja się nie zbuduje: KV-B0001 <linia>.` | `[ Check again ]` |
| options not kept | `KOVAL did not keep the options of this old build.` | `KOVAL nie zapisał opcji tego starego budowania.` | `[ Open new build ]` |

### 5.5 Allow until

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > example/backup > allow                                  alice |
|                                                                              |
| Allow RUSTSEC-2026-0707 for fips204 0.5.1 in this program, until a date.     |
| This fixes nothing. The program stays as it is.                              |
|                                                                              |
| Why (required, kept with later builds):                                      |
|>[ x86_64 release build; advisory says not affected                        ]< |
|                                                                              |
| Ends after:  [ 7 days ]  [*30 days*]  [ 90 days ]                            |
| or date:     [ 2027-01-21 ]                                                  |
|                                                                              |
| Ends 21 January 2027. Then the alert opens again.                            |
|                                                                              |
| [ Allow until 21 Jan 2027 ]   [ < Back ]                                     |
+------------------------------------------------------------------------------+
```

- Scope: one advisory (with its aliases), one package **and version**, one program. A new version or a new
  advisory is not covered. It is stored on the server per program; a build
  request may add one under the same rules, and every build records in its provenance which were applied.
- Reason: required, 10 to 200 characters. End date: required, at most 90 days ahead.
- Who: the person who builds, for their own programs. Under an administrator's `deny` floor only the
  administrator. Malicious: nobody.
- At the end date the alert opens again and the next build is judged without it. 7 days before, the row
  says `allowed, ends in 7 days`. Removing an exception needs a second Enter.
- Form errors: `Write why (at least 10 characters).` / `Pick an end date.` /
  `The date must be after today and at most 90 days ahead.`

### 5.6 Allowed

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > allowed                                                 alice |
|                                                                              |
| These are still in the programs. They are hidden from the alerts until       |
| the date.                                                                    |
|                                                                              |
|  ADVISORY            PACKAGE            PROGRAM            BY     ENDS       |
|> EXAMPLE-2026-0002   example-tar 1.1.0  example/clock      alice  in 7 days <|
|                                                                              |
| Why: "reads only files made by this program"                                 |
| Added 30 Nov 2026. Ends 29 Dec 2026, then the alert opens again.             |
|                                                                              |
| [ Remove... ]   [ < Guard ]                                                  |
|                                                                              |
| ------ after "Remove..." ------                                              |
| Remove this exception? The alert opens again now.                            |
| [ Keep it ]   [ Yes, remove ]                                                |
+------------------------------------------------------------------------------+
```

### 5.7 A refused build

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
| https://example.org/advisories/EXAMPLE-2026-0001                             |
|                                                                              |
|>[ Older builds of this project ]<  [ < Builds ]                              |
+------------------------------------------------------------------------------+
```

For a vulnerability under `deny` the middle part is
`VULNERABLE, refused by policy (deny). fips204 0.5.1, fixed in 0.5.2.`, then the command to update, then
`[ Allow until... ]` (if the user may) or `Only an administrator can allow this.`
Old database under `deny`: `REFUSED: the advisory database is 5 days old (limit 3). KV-P0003`.

### 5.8 A finished build with findings (the usual case under `warn`)

```
+------------------------------------------------------------------------------+
| KOVAL  build 5d90ab17                                                  alice |
|                                                                              |
| done     example/backup   v2.1                                               |
|                                                                              |
| GUARD: 1 known advisory (low). The program was built (policy: warn).         |
|        12 components identified. Database of 22 December.                    |
|                                                                              |
|>[ Update fips204 0.5.1 > 0.5.2   RUSTSEC-2026-0707 ]<                        |
|                                                                              |
| [ Components (12) ]  [ Log ]  [ Files ]  [ < Builds ]                        |
|                                                                              |
| +-- log ---------------------------------------------------------------+     |
| | warning: Guard: fips204 0.5.1, RUSTSEC-2026-0707, fixed in 0.5.2     |     |
| |     Finished release profile [optimized]                             |     |
| +----------------------------------------------------------------------+     |
+------------------------------------------------------------------------------+
```

The build says `done`; the warning is above the log and each finding opens its alert (5.3).

### 5.9 A finished build with nothing known

```
+------------------------------------------------------------------------------+
| KOVAL  build 1a8c6b3d                                                  alice |
|                                                                              |
| done     example/llm-runner   4b16c3735895                                   |
|                                                                              |
| GUARD: no known advisory in the 42 components identified.                    |
|        3 parts were NOT identified. Database of 22 December.                 |
|                                                                              |
| Not identified (they were not compared with anything):                       |
|   third_party/json     C++ code copied into the repository                   |
|   third_party/httplib  C++ code copied into the repository                   |
|   vendor/ggml          C code copied into the repository                     |
|                                                                              |
| [ Components (42) ]  [ Log ]  [ Files ]  [ < Builds ]                        |
+------------------------------------------------------------------------------+
```

### 5.10 Policy and database (administrator)

```
+------------------------------------------------------------------------------+
| KOVAL  Guard > policy and database                             admin: root   |
|                                                                              |
| Database                     date             state                          |
|   RustSec                    22 Dec 06:00     in use                         |
|   OSV, crates.io             22 Dec 06:00     in use                         |
|   OSV, Debian                -                not used yet                   |
|                                                                              |
| LAST UPDATE FAILED 22 Dec 12:00: network. The older copy is in use.          |
|                                                                              |
|>[ Update now ]<                                                              |
|                                                                              |
| Least strict policy anyone may use:   [ off ]  [*warn*]  [ deny ]            |
| Under deny, stop builds when the database is older than [ 3 ] days.          |
| With deny: a vulnerable build is refused. You grant the exceptions.          |
|                                                                              |
| [ Save policy ]  [ < Guard ]                                                 |
+------------------------------------------------------------------------------+
```

Others see the same facts and no controls: `Only an administrator can change this.`
Saving a stricter floor asks once more and says how many open alerts exist.

### 5.11 All other states

| State | English | Polish | Control |
|---|---|---|---|
| loading | `Loading...` (never "0 alerts" before the answer) | `Wczytuję...` | - |
| no database yet | `NOT CHECKED. This server has no advisory database yet. Nothing was compared.` | `NIESPRAWDZONE. Serwer nie ma jeszcze bazy luk. Niczego nie porównano.` | `[ Try again ]`; admin `[ Update now ]` |
| no builds | `No builds yet. Start one: New build.` | `Nie ma jeszcze budowań. Zacznij: Nowe budowanie.` | `[ New build ]` |
| no alerts, all identified | `No known advisory in the identified components of 4 programs.` + date | `Brak znanych luk w rozpoznanych składnikach 4 programów.` | `[ < Builds ]` |
| no alerts, partly | that line + `3 parts in 1 program were not identified.` | + `3 części w 1 programie nie rozpoznano.` | `[ Show them ]` |
| old database | `OLD DATA: database of 14 Dec (8 days). Newer problems are not listed.` | `STARE DANE: baza z 14 XII (8 dni). Nowszych problemów tu nie ma.` | admin `[ Update now ]` |
| update failed | `Last update failed. Using the database of 20 Dec.` | `Aktualizacja się nie udała. Używana baza z 20 XII.` | admin screen |
| server without Guard | no column, no button; `This server has no Guard. Ask the administrator to update KOVAL.` | `Ten serwer nie ma Guarda. Poproś administratora o aktualizację KOVAL.` | `[ < Builds ]` |
| no build role | `You can look, not build or allow. Role needed: koval-build.` | `Możesz oglądać, nie budować ani dopuszczać. Potrzebna rola: koval-build.` | `[ < Back ]` |
| not found or not yours | `Not found. It may be closed or not yours.` | `Nie znaleziono. Może już zamknięte albo nie Twoje.` | `[ < Guard ]` |
| rate limited | `Too many requests; the panel tries again in a moment.` | `Za dużo zapytań; panel spróbuje za chwilę.` | - |
| server unreachable | `Cannot reach KOVAL. Shown: what was loaded at 14:02.` | `Brak połączenia z KOVAL. Widać stan z 14:02.` | `[ Try again ]` |
| advisory withdrawn | `Withdrawn by its source on 23 Dec.` (history) | `Wycofane przez źródło 23 XII.` | - |
| session ended | the login screen with the reason | ekran logowania z powodem | `[ Log in ]` |

Path from login to fix, by mouse: attention line, row, `Check newest commit`, `Build main`. By keyboard:
Enter, Enter (or Tab to another row first), Enter, Enter. Back is the last control of its action row; focus wraps, so Shift-Tab from the first item reaches the
last control of the screen.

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
not rated  no fix yet: example-zip 0.4.0     example/notes        GA-c2e88f01
low        update fips204 0.5.1 > 0.5.2      example/backup       GA-7f3a9c10

Next: koval guard show GA-0b41d2aa
```

```
$ koval guard check https://example.org/team/llm-runner.git
No known advisory in the 42 components identified (commit 4b16c3735895).
3 parts were NOT identified. Database of 22 December.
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
 "alerts":[{"id":"GA-7f3a9c10","state":"open","kind":"vulnerability","severity":"low",
   "advisory":"RUSTSEC-2026-0707","aliases":["GHSA-p9j3-gfcv-m6fg"],
   "program":{"project":"https://example.org/team/backup.git","package":"backup","binary":null},
   "component":{"ecosystem":"crates.io","name":"fips204","version":"0.5.1","found_by":"cargo_lock"},
   "fix":{"action":"update","versions":["0.5.2"]},
   "published_after_build":true,
   "builds":[{"job":"5d90ab17-...","commit":"a81f0c2...","target":null,"machine":"nas"}]}]}
```

```json
{"schema":1,"type":"guard_check","verdict":"none_known_partial","would_refuse":false,"policy":"warn",
 "commit":"4b16c373...","database":{"updated_at":"2026-12-22T06:00:00Z","stale":false},
 "components":{"identified":42,"not_identified":[{"path":"third_party/json","why":"copied_cpp_code"},
     {"path":"third_party/httplib","why":"copied_cpp_code"},{"path":"vendor/ggml","why":"copied_c_code"}]},
 "findings":[]}
```

```json
{"schema":1,"type":"error","code":"KV-P0002","message":"refused by Guard: ...",
 "details":{"job":"7c1e...","findings":[{"advisory":"EXAMPLE-2026-0001","kind":"malicious"}],
   "next":["koval guard findings 7c1e..."]}}
```

When the policy would refuse, `guard_check` has `"would_refuse":true` and `"code":"KV-P0002"` (or
`KV-P0003`), for example `{"schema":1,"type":"guard_check","would_refuse":true,"code":"KV-P0002",...}`.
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
| attention line | `GET /guard/summary` | yes | programs affected, refused in 7 days, not checked, database date, stale, last update error, policy. Refreshed once a minute: `/jobs` already uses 6 of 20 requests |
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
5. Exceptions are stored per program; `POST /build` may carry `guard` and a new exception, checked by the
   same rules; `koval.toml` only tightens.

## 8. Shorter designs

### 8.1 New build with options and dry run

```
+------------------------------------------------------------------------------+
| KOVAL  new build                                                       alice |
|                                                                              |
| Project >[ https://example.org/team/backup.git                        ]<     |
| Version  [ main                 ]                                            |
| Machine  [ nas: x86_64, measured 12 Dec ]   [ Another machine... ]           |
|                                                                              |
| Package  [            ]  Program [            ]  Target [ as machine   ]     |
| Guard    [*warn*]  [ deny ]        (the server allows warn or stricter)      |
|                                                                              |
| [ Show what will happen ]   [ < Builds ]                                     |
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

A table under the build: file, kind (program, library, other), size; then `[ Signatures ]  [ < Build ]`.
Needs `GET /build/{id}/files` (name, kind, size, digest) and `koval job fetch <id> [--out DIR]` (new;
today there is only the whole `.tar.gz` over the API). A page cannot send a file, so the screen shows the
command, on SSH and in a browser. PL: `Pobierz wszystkie jednym poleceniem:`.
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
| attention | N built programs have known advisories. Open | N gotowe programy mają znane luki. Otwórz |
| no alerts | Guard: no open alerts. | Guard: brak otwartych alertów. |
| partial | No known advisory in the N components identified. M parts were not identified. | Brak znanych luk w N rozpoznanych składnikach. M części nie rozpoznano. |
| nothing | No component was identified. Nothing was compared. | Nie rozpoznano żadnego składnika. Niczego nie porównano. |
| old | OLD DATA: database of DATE. | STARE DANE: baza z DATE. |
| not checked | NOT CHECKED. | NIESPRAWDZONE. |
| update | update X A to B | zaktualizuj X z A do B |
| advisory | advisory | komunikat (o luce) |
| allowed list | Allowed; Remove; Keep it | Dopuszczone; Usuń; Zostaw |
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

Read in the public OxiTerm repository on 2026-12-22 (`main` ca74cce, `dev` 92394fb); the prototype of
section 12 ran on a build from `dev` of 18 December. Gaps of the graphical appearance: section 12.6.

1. `<table>` (used by the panel today) is documented on `dev`, not on `main`.
2. No page key bindings, no Esc, no letter shortcuts, no key help. `q` quits an SSH session when no input has
   the focus: with a form on screen that is one Tab away from losing typed text. **PgUp / PgDn do nothing
   over SSH**: the input decoder reads arrows and Shift-Tab but no `ESC [ n ~` keys (read and tried).
3. No way to choose the initially focused control; it follows document order. The prototype draws the
   navigation first and puts it last in the document with `position: absolute`.
4. No radio, checkbox, select or date field: built from buttons with `*marks*` and a text input.
5. No multi-line input (the reason is one line).
6. No links in a terminal (`open:` is web only) and no clipboard action found: commands and addresses must
   be selected by hand.
7. No file upload (hardware profile) and no download from a page.
8. Borders and the scrollbar are drawn with Unicode; how they look without it was not checked. Design: no
   information in borders.
9. Severity colour works for table cells through data classes; plain `<text>` needs one `bind-show` per value.
10. U.PatchOps (append to lists) is planned: tables are re-sent whole. At most 1000 rows: page the alerts.
11. On a phone the cell grid is 40 columns wide: a page needs its own `_mobile.thtml` (section 12).

Also in KOVAL's panel: the empty list says `Start one with: koval build`, a command that does not exist.

## 11. Questions for a real user

1. When did you last learn that a program you run had a known problem, and what did you do then?
2. Looking at the first screen: what do you think you should do now?
3. What does "no known advisory, 3 parts not identified" mean to you? Would you install that program?
4. You cannot update today. Who should be able to silence the warning, and for how long?
5. Where would you want to hear about a new problem: the panel, a message, your CI, or nowhere until you build?

## 12. Graphical interface

The same GUI as a real graphical page: `?gui=1` in the browser (display list, proportional text, rounded
cards, SVG icons). A prototype with invented data and no server code was run on an OxiTerm server and
photographed in headless Chrome at 1280x800 and at 390x844; the same pages were used over SSH at 80x24.
Screens: builds, alerts, one alert, check before a build, exception, refusal, nothing known.

### 12.1 One page, two appearances

Terminal style is the default; `@media (render: gui)` adds the sans font, sizes, corner radius and filled
buttons. Markup, order and words are the same. Differences:

| | In a terminal | Graphical |
|---|---|---|
| Severity | ASCII mark + word + colour: `X` `!` `?` `i` `-` | SVG shape + word + colour: octagon, triangle, square, circle, ring |
| Buttons | bordered, 3 rows | rounded; one filled amber button per screen |
| Titles | bold | 24 px; card titles 16 px bold; facts 14 px grey; commands monospace |
| Cards and rows | box-drawing borders | 1 px border, 10 to 12 px radius |
| Hover / focus | border turns amber / `>` `<` | border and background / `>` `<` |

Icons become unreadable blocks in a terminal, so SSH shows the ASCII mark instead (`bind-show="_is_web"`).
Colours are the site's: background `#0f151d`, panel `#16202b`, text `#d7dde5`, accent `#ffb454`,
blue `#79c0ff`, red `#ff7b72`, grey `#8492a3`.

### 12.2 Layout and sizes

The unit is the cell, about 10 x 20 px. Desktop page: 80 x 24 cells in a terminal; graphical 98 x 28 cells
(980 x 560 px, all the stock web client shows at 1280 x 800), with padded cards and space between blocks.
Side navigation of 18 cells (logo, Builds, Guard with its count, New build; user and database date
under them), content beside it. Buttons and navigation entries are 3 rows (60 px) high, rows of the build
list 3 rows too: large targets for mouse and finger. Line heights are whole rows (20 or 40 px), otherwise
images, placed in whole cells, drift away from their text.

One main action per screen: see what to do; open the alert; check the newest commit; check again; allow
until; older builds; files.

### 12.3 Phone

OxiTerm treats a browser narrower than 800 px as a phone and loads `name_mobile.thtml` if it exists. Ours is
40 cells wide: the navigation becomes three tabs under the logo, cards stack, main buttons take the whole
width, the list row shows the time under the name. At 390x844 every prototype screen fits or scrolls by
swipe (swipe tried on a window shortened to 500 px). SSH clients always get the desktop file.

### 12.4 States

Those of 5.11, with the same words. Graphical form: loading, empty, old data, no permission and errors are a
card in place of the content, with its one button; old data is a red-bordered card above the content.
An old or unknown result never gets the grey "nothing known" look: it has its own shape and word.
These states are designed, **not built in the prototype**.

### 12.5 What was tried

The path alert, check, exception:

| | Result |
|---|---|
| graphical, mouse | worked; a click at the right edge of a row opens it; hover highlights; the wheel scrolls |
| graphical, keyboard | worked with Tab and Enter; typing into the reason field worked; PgUp / PgDn scroll |
| graphical, touch (emulated phone) | taps worked; swipe scrolled a page longer than the screen |
| SSH, mouse (SGR) | worked; clicks on a button's border and at a row's end count; hover and wheel work |
| SSH, keyboard | worked with Tab and Enter; Space and `b` scroll; **PgUp / PgDn did not** |

Not tried: the native window (`oxiterm-gui` was not built), a real phone and its on-screen keyboard, a real
terminal emulator (SSH was driven by a script that speaks its mouse codes), Shift+drag, a screen reader.
The prototype only navigates: the 7 / 30 / 90 day buttons do not move the selection, the reason is not
checked, nothing is sent to a server, and some rows and buttons open the screen of another example program
or their own.

### 12.6 What OxiUI cannot do yet

In the order they should be asked for.

| # | Need | What happens today |
|---|---|---|
| 1 | A web page without the client's own window: no "OxiTerm Console" bar with its dead buttons, the whole viewport | a frame capped at 1000 x 700 px; on a phone the bar takes 48 px |
| 2 | Focus reset to the first control on every page load, or a way to name it; `:focus` styling | the focus is kept by internal node number across pages and can land on any control (seen: the second button of "nothing known"; it could be "Build it anyway"); it is two characters, `>` `<` |
| 3 | An input with its placeholder, the page font and no underline filling | monospace underscores, no placeholder |
| 4 | Width conditions in `@media`, or a root that fills the viewport | fixed cell sizes; a second file for phones |
| 5 | `ESC [ n ~` keys over SSH (PgUp, PgDn, Home, End) | ignored |
| 6 | Show or hide by render mode (cells or graphical) | only `_is_web`, wrong for a browser in cell mode |
| 7 | Spacing and sizes finer than a cell, in graphical mode | gaps are 10 or 20 px steps |
| 8 | Images at fractional positions | icons drift when a row or column is fractional |
| 9 | Larger text never clipped | descenders are cut unless `line-height` is a whole row |
| 10 | A choice control with its selected state | buttons and a `*` |
| 11 | The scroll line `PgDn line 1/3` off or replaced on a phone | drawn over the content |
