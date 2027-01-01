# Panel (OxiUI)

`koval-panel` is the App Server of KOVAL's panel: OxiTerm (OxiUI) draws the page
`panel.thtml` in a terminal over SSH or in a browser, and every click
that needs data goes to `koval-panel`, which calls KOVAL's API **with the user's
own token** and answers with a state patch. The page decides nothing.

| Screen | What it shows |
|---|---|
| Login | The device flow of the server's identity provider (address and code; in a browser a button opens the address). There is no other way in: without the provider nobody signs in to the panel (break-glass works with the `koval` command) |
| No role yet | Whoever is signed in at the provider and has no role here: their number, the field for an invitation password, and whether a request of theirs waits (`GET`, `POST /access/request`). No other screen opens from it. `Look again` renews the sign-in and lets them in once they have a role |
| Builds | The user's last 50 builds (`GET /jobs`) as an OxiTerm `<table>`, refreshed every 10 s |
| One build | Status and timing every 3 s, the newest 200 lines of the log live (`GET /build/{id}/log/stream`, [api.md](api.md); a server without it: `GET /build/{id}/log` every 6 s), cancel with a second confirmation (`POST /build/{id}/cancel`) |
| Guard | How old the advisories are, a failed update, and the open alerts, the worst first (`GET /guard/status`, `GET /guard/alerts`): what to do, in which program. A row opens the advisory, the builds that have it and the command that repairs it. The build list has the column GUARD (`*`: old data), one build shows what was found ([guard.md](guard.md)). An open alert can be allowed for a time. `Allowed`: the exceptions that there are, one's own or everybody's, and ending one with a second confirmation (`GET`, `DELETE /guard/exceptions`, and under `/admin`) |
| Webhooks | The user's webhooks (`GET /webhooks`): add an address and secret (`POST /webhooks`, needs the build role), delete with a second confirmation (`DELETE /webhooks/{id}`) |
| Install on another computer | From a build (its project and ref) or with an address and ref: a one-time code, the time left, the line to type there, the server it must name and a warning (English and Polish). One's own codes and passes with their notes, withdraw with a second confirmation. [api.md](api.md#installing-on-another-computer) |
| Events of a build | From the page of a build: what happened to it, in order (`GET /build/{id}/events`) |
| My events | For everybody, under `More`: what this person did and what happened to what is theirs (`GET /events`), with the same search line without `person` |
| Event log (administrators, and whoever has `audit.read`) | Everybody's lines, newest first, 50 on a page (`GET /admin/events`); a search line; one line with all its fields, and from there the lines of the same person, build or event |
| Others' builds (whoever has `job.read:all`) | Reached only under More, never mixed into one's own list: the newest 50 of everybody (`GET /admin/jobs`) with their accounts, and the page of each, which says all the time that the build is not the reader's and whose it is. Its log is read when somebody presses `Read log`; cancelling asks a second time and names the person (`POST /admin/build/{id}/cancel`, `job.cancel:all`). Report, parts and events as for one's own, under `/admin` ([below](#builds-of-others)) |
| More | The way to Computers and Approvals, for administrators and auditors also the builds of others, Accounts, Plugins, the event log and what root did |
| Computers | What proves that it is this person ([second-factor.md](second-factor.md)): their computers and phone code, how to add a computer, how to take one away; with the panel's key also setting up a phone code, taking a computer away and closing the administrator's part |
| Plugins (administrators) | The plugins with their state, which one builds which language, what reads the finished programs, where SWARog comes from, and what fails now. One plugin whole: what it may do, what KOVAL found, what is new, its files. Import, throw away and switch off happen at once; letting in, blocking, removing, revoking a publisher and the policy are only asked for. A publisher is added with `koval`, where its file is |
| Report of a build | From the page of a build: whether the program fits the processor, what SWARog replaced and which places it could not, which files nobody read, which plugins took part (a blocked one first), and options that may help. `All its parts`: every part that Guard found, and where it comes from (`GET /build/{id}/guard`); the first 2000, the rest with `koval guard parts`. `Ask plugins`: each address of a plugin in use that is about a build and that this person may ask (`GET /plugins`, [api.md](api.md#the-interface-of-a-plugin)), and its answer as plain text, on every page named as the words of that plugin. What needs a filter first: `koval plugin call` |
| Approvals | The dangerous acts that this person asked for in the panel ([frontends.md](frontends.md)): what each does, that nothing has happened yet, the command `koval approve NUMBER`, and how it ended, without a refresh. The panel holds no key of a person |
| What root did | Each act of root past the administrators ([emergency.md](emergency.md)), whole, page by page; those of one release as one entry. It can be put away only after its last page was on the screen; whoever has a second factor opens the administrator's part first, on this screen with a phone code or with `koval unlock` and `koval admin root` |
| Notices (administrators) | What this person has not looked at yet ([notices.md](notices.md)): dangerous acts of any administrator, and notices, in one text page by page. "I have read it" puts away only what stood there to its end, each notice with the number it counted; whoever has a second factor opens the administrator's part first, on the same screen. `How I am told`: every reason and its way, whether the server sends mail, and to which address. More counts at once; less of a reason that is told at once is only asked for, and changes nothing before it is approved |
| Access (administrators) | Who asks for a role here, each with their number and the line for the role file, whole or not at all; put a request away. Invitations: make one (its password is shown once), list them, withdraw one. **KOVAL gives no role by itself:** root writes the role file, or the role is given at the identity provider ([roles.md](roles.md#somebody-asks-for-access)) |
| Accounts (administrators) | The users and service accounts that have signed in, and a live break-glass token (`GET /admin/tokens`): block with a second confirmation, restore a blocked account |

Webhooks and accounts are loaded when the screen is opened, after a change and on `Refresh`; they are not
refreshed by themselves (KOVAL limits requests per minute). The panel calls them through `koval-client`,
with redirects off: the login and a webhook secret go to `KOVAL_URL` only.

Rules (from [auth-keycloak.md](auth-keycloak.md#panel-oxiui-app-server)), and where they are tested
(`clients/panel/src/tests.rs`, against a fake KOVAL and a fake OxiTerm):

- Tokens live only in `koval-panel`, in a map from OxiTerm session id to login. They never enter a
  state patch (the tests check every byte sent to OxiTerm). A webhook secret is never sent back. Two exceptions, by
  design: an install code and an invitation password are shown to the person who made them, and leave the page on every way off that screen.
- The panel's log lines carry no token and no secret.
- An unknown session is logged out; there is no fallback to another session.
- Pushes to one session go one after the other, each to its end, and an answer waits for the one before: no line of a log lands on the screen after it.
- A `404` from OxiTerm on a push means the session is gone: its login is dropped; a signed-in
  session is also revoked at the identity provider.
- Somebody without a role has one screen: the panel looks at that before every press, whatever the page sends, and until KOVAL
  has answered `/whoami` nothing else is asked for them. An invitation password goes into one request and leaves the page after
  every try. Such a session ends after 30 minutes without input, and at most 64 of them exist at a time.
- A build opens only from the list it stands in: one's own, or that of everybody under More. KOVAL checks the right again.
- Project names, refs, errors and log lines come from users and builds: control, bidirectional and
  zero-width characters are removed and lengths are capped before they are shown.
- `/events` needs the shared `OXITERM_APP_TOKEN` (compared in constant time); `koval-panel` refuses
  to start without one of at least 16 characters.
- A signed-in session without input for 8 hours is logged out.

## What waits for you

Above the list of builds stand, one line each: acts of root that this person has not seen, how many dangerous acts of any administrator they have not looked at, how many people ask for a role here (asked when
the list is opened or refreshed, at most once a minute, and not by itself while it stands there; without an answer the line says that
it is not known), acts that wait for their approval, and how others ended, until the person has opened them. A line opens its screen.

- **A link `?act=NUMBER`** (six digits, given on by OxiTerm) is looked up after the sign-in and starts nothing. For the number of
  another person, of another program or of an act that is over the panel says the same, because KOVAL does.
- KOVAL tells how an act ended for an hour. After that the panel says that the end is not known, never that nothing happened.
- **Without a key of its own** the panel sees only what was asked for in it; what other programs asked for in a person's name KOVAL
  tells only to a program with a key, so the panel names `koval approve`.
- **With one** (`KOVAL_PANEL_KEY_FILE` or the systemd credential `panel-key`; [api.md](api.md#the-panels-own-key)) it lists all of them, and a person
  with a phone code can read, approve, refuse or disown an act in it. `koval approve` still stands first: there the text does not pass
  through the panel. The word and a new code count only after the last page of the text was on the screen, for just the text that stood there.
  A text with signs that the panel cannot show is not shown at all and cannot be approved there. No code is kept or logged.
- A key that KOVAL does not know takes nothing away: the panel goes on as one without a key.
- Right after its start KOVAL takes no signed request for about ten seconds. The panel then says how many are left; a code that was typed is still good.

- `Polski` / `English` in the top line changes the language of the screens that have two; the older ones (webhooks, install
  codes, accounts) are English.

The page is made from `clients/panel/pages/panel.thtml` and `more.thtml` by `koval-panel pages`: `@name@` is a label, once in each language
(`src/pages.rs`), so the two files alone are no page.
`panel_mobile.thtml` is made from the same source for a browser narrower than 800 pixels.

## Webhooks and accounts

**Who and when.** A person whose CI or chat should hear that a build ended adds a webhook once, then comes back
only when an address changes or a delivery stops. An administrator opens the accounts to take access away
(someone left, a machine was lost) and to give it back; rarely, and sometimes in a hurry. New people and
machines are added at the identity provider, not here.

**What can go wrong, and what the screens do about it.**

| Risk | Answer |
|---|---|
| A secret stays on screen or in the page | every way off a screen empties it; the webhook secret is emptied after each try, also a refused one |
| The wrong row is deleted or revoked | a row only opens it; then `Delete` / `Revoke`, then `Yes`, with its name or address in view |
| An answer arrives after the user moved on | it does not move the screen; a failed delete, revoke or restore is still reported |
| `Yes` or `Add` is pressed twice | one change at a time: the second press does nothing |
| No build role, no admin role | a sentence that says which role is needed, not an error code alone |

## Builds of others

**Who and when.** An administrator whose server is full, or whom somebody asked why their build fails; seldom, and on purpose, as with
`koval job ... --all`.

- **Opening the page reads no log.** Each press on `Read log` is one reading: a line in KOVAL's event log, which the owner sees as that of an
  administrator, and one of the contents that the notice [`reading`](notices.md) counts, as answers of plugins are too (more than 50 within an hour are told). So the panel never reads such a log again by
  itself. KOVAL closes a live one when the token that opened it ends; then the page says that the build may still go on, and somebody presses again.
- **Whose a build is** stands in no list of KOVAL's. The panel takes it from the event log (`GET /admin/events`; each look into it is a line there: up to three for a list, none when all are known already) and the accounts
  (`GET /admin/tokens`). Without these rights, or when the line is gone, it says "not known" or the number of the account.
- **What a person presses is signed with the open part of the administrator; what the panel repeats is not:** the state of the build, every 3 seconds, goes unsigned,
  or a page left open would hold the part open. The live log is one request of a press and goes on after the part has closed.
- **Where KOVAL refuses the unsigned question,** the panel asks it once and not again, leaves the page as it is and says that it does not renew itself any more. `Refresh` and the other buttons ask anew.
- The program of somebody else's build comes only with `koval job download ID --all`; an install code is made only for one's own.

## The event log

**Who and when.** Somebody whose build failed or was cancelled wants to know what happened and when. An administrator, or an auditor who
administers nothing, looks for one thing: who did this, what was refused last night. The entry is under
`More`.

The search line takes `person=7 result=refused since=2h event=sign.in job=<id> plugin=<id> until=2026-12-25`, or only the values. What is
not understood is said and nothing is asked. The sentences are the same as in `koval log`; `Polski` / `English` changes the
language of these two screens (at first that of `koval-panel`, `KOVAL_LANG`). Nothing refreshes by itself: every reading of the
log is a line in it.

| State | What the screen says |
|---|---|
| Loading, empty, no line fits | each in its own words under the table |
| A long log, not searched to the end | that it is not, and which button goes on; never "nothing found" |
| The server cannot write it; damaged (only on `Event log`: owners of a build are not told) | a red line above the table; the lines that can be read stay |
| No right, or taken away meanwhile | which right it is; nothing of the log stays on the page |
| Too many requests, no answer | what to press |

Words of strangers are not in the list; on the page of one line they stand in quotation marks which they cannot close.
A change that KOVAL made and could not write into its event log is told on the signed-in screens until the next click.

The buttons at the bottom of each screen lead to the others, so a keyboard is enough (Tab, Shift-Tab, Enter).
`Accounts` exists only for administrators; KOVAL checks the role again on every call.

## Running

`deploy/setup.sh` installs the panel as two services ([install.md](install.md#the-panel)). By hand, to try it:

```bash
koval-panel pages /srv/koval-panel             # writes panel.thtml and panel_mobile.thtml
export OXITERM_APP_TOKEN=$(openssl rand -hex 32)
export KOVAL_OIDC_ISSUER=https://id.example.com/realms/koval KOVAL_PANEL_CLIENT_SECRET_FILE=/etc/koval/panel-secret
KOVAL_URL=http://127.0.0.1:8090 OXITERM_URL=http://127.0.0.1:8081 koval-panel serve   # listens on 127.0.0.1:8092
OXITERM_APP_SERVER=http://127.0.0.1:8092/events oxiterm-cli serve /srv/koval-panel/panel.thtml --web-port 8081
```

| Variable | Default | Meaning |
|---|---|---|
| `KOVAL_URL` | `http://127.0.0.1:8090` | KOVAL server |
| `OXITERM_URL` | `http://127.0.0.1:8081` | OxiTerm web port (pushes) |
| `OXITERM_APP_TOKEN` | (required) | shared secret with OxiTerm |
| `OXITERM_APP_TOKEN_FILE` | none | a file with that secret, in place of the variable |
| `KOVAL_PANEL_LISTEN` | `127.0.0.1:8092` | address of `/events` |
| `KOVAL_PANEL_CLIENT_ID` | `koval-panel` | the panel's client at the identity provider (device flow) |
| `KOVAL_PANEL_CLIENT_SECRET_FILE` | none | secret of that client, when it is confidential |
| `KOVAL_OIDC_ISSUER` | none; **required with a client secret** | address of the identity provider, the same value as the server's. The panel signs in only there |

`koval-panel --check-config` says whether the panel would start with these settings (exit 0 or 1). It opens no port and asks nobody.

Since December 2026 a panel with a client secret does not start without `KOVAL_OIDC_ISSUER`; the client of the
shipped Keycloak realm has a secret, so add the line when you update. If KOVAL names another provider than this
setting, nobody can sign in to the panel until the two agree (`KV-A0015`). Without a client secret the setting is
optional, and the panel uses the provider that KOVAL names. The login page may be on another host than the issuer,
but it must be `https`, and the button in the browser opens only an address on the same site (scheme, host and
port) as the one shown.

Needs an OxiTerm with the `<table>` element (OxiUI stage U.Table, December 2026).

## Limits of this version

- The secret of a phone code is shown as text to type, not as a QR code.
- A publisher's file cannot be given to the panel, and the files in the import folder are not listed: KOVAL has no call for either.
- The log is the newest 200 lines as one text: an OxiTerm patch replaces a value whole. The full log
  stays in KOVAL (`koval job log`). OxiUI's planned list operations in patches (U.PatchOps) will allow
  appending lines.
- Logins are kept in memory: restarting `koval-panel` logs everyone out.
- The report of a build is a choice of its `build_metadata`; all of it: `koval job status --json`.
- No build can be started from the panel yet; no personas; the administrator screens are those under More.
- A webhook or account list shows at most 200 rows (`koval webhook list`, `koval token list` show all).
- The webhook and account screens are checked by tests against a fake KOVAL and fake OxiTerm, and the page by
  `oxiterm-cli check`; not yet by eye in a terminal or a browser.
- The sign-in, the way from an invitation to a role, the builds of others, the phone code, the administrator's part, acts, notices and a panel with a wrong key are tested with the real server
  (`clients/cli/tests/computer_server/panel.rs`): there only OxiTerm and the identity provider are stand-ins. No real phone was used.
- What plugins say about a build is tested against a fake KOVAL only; with the real server only that no plugin is in use.
- The screens of the event log were checked by eye in a browser and in an 80x24 SSH terminal with the keyboard alone, against a real KOVAL
  server with a stand-in identity provider.
- The other screens were checked by eye in a browser (OxiTerm web client) and in an 80x24 SSH terminal, with a sample API and
  with a real KOVAL server building in Firecracker (live log, cancel, a rebuild with SWARog); not yet
  with a login at an identity provider.
