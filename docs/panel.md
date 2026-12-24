# Panel (OxiUI)

`koval-panel` is the App Server of KOVAL's panel: OxiTerm (OxiUI) draws the page
`panel/pages/panel.thtml` in a terminal over SSH or in a browser, and every click
that needs data goes to `koval-panel`, which calls KOVAL's API **with the user's
own token** and answers with a state patch. The page decides nothing.

| Screen | What it shows |
|---|---|
| Login | Keycloak device flow (address and code; in a browser a button opens the address), or an API token when the server runs in `legacy` or `both` mode |
| Builds | The user's last 50 builds (`GET /jobs`) as an OxiTerm `<table>`, refreshed every 10 s |
| One build | Status and timing every 3 s, the newest 200 lines of the log live (`GET /build/{id}/log/stream`, [api.md](api.md); a server without it: `GET /build/{id}/log` every 6 s), cancel with a second confirmation (`POST /build/{id}/cancel`) |
| Webhooks | The user's webhooks (`GET /webhooks`): add an address and secret (`POST /webhooks`, needs the build role), delete with a second confirmation (`DELETE /webhooks/{id}`) |
| API tokens (administrators) | Active API tokens, with Keycloak users and service accounts on request (`GET /tokens`): create (the token is shown once), revoke with a second confirmation, restore a blocked Keycloak user |

Webhooks and tokens are loaded when the screen is opened, after a change and on `Refresh`; they are not
refreshed by themselves (KOVAL limits requests per minute). The panel calls them through `koval-core`,
with redirects off: a token and a webhook secret go to `KOVAL_URL` only.

Rules (from [auth-keycloak.md](auth-keycloak.md#panel-oxiui-app-server)), and where they are tested
(`panel/src/tests.rs`, against a fake KOVAL and a fake OxiTerm):

- Tokens live only in `koval-panel`, in a map from OxiTerm session id to login. They never enter a
  state patch (the tests check every byte sent to OxiTerm). One exception, by design: a token an
  administrator has just created is in the answer to that click, shown once, and emptied from the page on
  every way off that screen. The panel does not keep it. A webhook secret is never sent back.
- The panel's log lines carry no token and no secret.
- An unknown session is logged out; there is no fallback to another session.
- A `404` from OxiTerm on a push means the session is gone: its login is dropped; a signed-in
  session is also revoked at Keycloak.
- A user can open only builds of their own list; KOVAL checks ownership again.
- Project names, refs, errors and log lines come from users and builds: control, bidirectional and
  zero-width characters are removed and lengths are capped before they are shown.
- `/events` needs the shared `OXITERM_APP_TOKEN` (compared in constant time); `koval-panel` refuses
  to start without one of at least 16 characters.
- A signed-in session without input for 8 hours is logged out.

## Webhooks and API tokens

**Who and when.** A person whose CI or chat should hear that a build ended adds a webhook once, then comes back
only when an address changes or a delivery stops. An administrator opens the tokens to give a machine or a
colleague access, to take it away (a lost token, someone left) and to unblock a Keycloak user; rarely, and
sometimes in a hurry.

**What can go wrong, and what the screens do about it.**

| Risk | Answer |
|---|---|
| A new token is lost before it is copied | it has a screen of its own with one button, `Done`; a failed reload after creating never replaces it |
| A token or secret stays on screen or in the page | every way off a screen empties it; the webhook secret is emptied after each try, also a refused one |
| The wrong row is deleted or revoked | a row only opens it; then `Delete` / `Revoke`, then `Yes`, with its name or address in view |
| An administrator revokes the token in use | the screen says so before `Yes` (API tokens; a Keycloak login is not recognised) |
| An answer arrives after the user moved on | it does not move the screen; a failed delete, revoke or restore is still reported; a token created that way is not shown and the user is told to revoke it |
| `Yes` or `Create` is pressed twice | one change at a time: the second press does nothing |
| The answer to `Create` is lost or broken | the user is told a token with that name may exist and should be revoked |
| No build role, no admin role | a sentence that says which role is needed, not an error code alone |

The buttons at the bottom of each screen lead to the others, so a keyboard is enough (Tab, Shift-Tab, Enter).
`Tokens` exists only for administrators; KOVAL checks the role again on every call.

## Running

```bash
koval-panel pages /srv/koval-panel             # writes panel.thtml
export OXITERM_APP_TOKEN=$(openssl rand -hex 32)
KOVAL_URL=http://127.0.0.1:8090 OXITERM_URL=http://127.0.0.1:8081 koval-panel serve   # listens on 127.0.0.1:8092
OXITERM_APP_SERVER=http://127.0.0.1:8092/events oxiterm-cli serve /srv/koval-panel/panel.thtml --web-port 8081
```

| Variable | Default | Meaning |
|---|---|---|
| `KOVAL_URL` | `http://127.0.0.1:8090` | KOVAL server |
| `OXITERM_URL` | `http://127.0.0.1:8081` | OxiTerm web port (pushes) |
| `OXITERM_APP_TOKEN` | (required) | shared secret with OxiTerm |
| `KOVAL_PANEL_LISTEN` | `127.0.0.1:8092` | address of `/events` |
| `KOVAL_PANEL_CLIENT_ID` | `koval-panel` | Keycloak client (device flow) |
| `KOVAL_PANEL_CLIENT_SECRET_FILE` | none | secret of that client, when it is confidential |

Needs an OxiTerm with the `<table>` element (OxiUI stage U.Table, December 2026).

## Limits of this version

- The log is the newest 200 lines as one text: an OxiTerm patch replaces a value whole. The full log
  stays in KOVAL (`koval job log`). OxiUI's planned list operations in patches (U.PatchOps) will allow
  appending lines.
- Logins are kept in memory: restarting `koval-panel` logs everyone out.
- The page of a build does not show its `build_metadata`, the build's warnings included
  (`koval job status --json` has them).
- No build can be started from the panel yet; no personas; the only administrator screen is API tokens.
- A webhook or token list shows at most 200 rows (`koval webhook list`, `koval token list` show all).
- The webhook and token screens are checked by tests against a fake KOVAL and fake OxiTerm, and the page by
  `oxiterm-cli check`; not yet by eye in a terminal or a browser, nor against a real KOVAL.
- The other screens were checked by eye in a browser (OxiTerm web client) and in an 80x24 SSH terminal, with a sample API and
  with a real KOVAL server building in Firecracker (live log, cancel, a rebuild with SWARog); not yet
  with a Keycloak login.
