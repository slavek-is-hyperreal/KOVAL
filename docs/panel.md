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

Rules (from [auth-keycloak.md](auth-keycloak.md#panel-oxiui-app-server)), and where they are tested
(`panel/src/tests.rs`, against a fake KOVAL and a fake OxiTerm):

- Tokens live only in `koval-panel`, in a map from OxiTerm session id to login. They never enter a
  state patch (the tests check every byte sent to OxiTerm).
- An unknown session is logged out; there is no fallback to another session.
- A `404` from OxiTerm on a push means the session is gone: its login is dropped (and revoked at
  Keycloak).
- A user can open only builds of their own list; KOVAL checks ownership again.
- Project names, refs, errors and log lines come from users and builds: control, bidirectional and
  zero-width characters are removed and lengths are capped before they are shown.
- `/events` needs the shared `OXITERM_APP_TOKEN` (compared in constant time); `koval-panel` refuses
  to start without one of at least 16 characters.
- A session without input for 8 hours is logged out.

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
- No build can be started from the panel yet; no personas, no admin screens.
- Checked by eye in a browser (OxiTerm web client) and in an 80x24 SSH terminal, with a sample API and
  with a real KOVAL server building in Firecracker (live log, cancel, a rebuild with SWARog); not yet
  with a Keycloak login.
