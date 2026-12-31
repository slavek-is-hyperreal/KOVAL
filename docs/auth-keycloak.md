# Authentication and authorization: the identity provider

KOVAL lets people and machines in only through an OpenID Connect identity provider. There are no API tokens and no
mode without accounts. `deploy/setup.sh` installs Keycloak for who has no provider; this page describes that setup, and
[below](#a-provider-of-your-own) what another provider has to offer. Roles of your own, Google and Microsoft: [roles.md](roles.md).

Status: server verifier, CLI device flow, service accounts, break-glass,
issuer discovery and the Keycloak deployment files are implemented (2026-12).
The panel (`panel.md`) and the live log stream (`api.md`) exist.
The server takes tokens of Google and Microsoft with a [role file](roles.md); `koval login` and the panel do not yet.
**Planned, not implemented:** a
production-grade Keycloak setup (the shipped deployment uses `start-dev`),
and ML-DSA token signatures (Keycloak does not offer them yet). Owner decision
2026-12-18: users, sign-up, login (including Google) and roles come from
Keycloak; the panel is per user; the main panel is an OxiUI client.

## Goals

- One identity source for the CLI, the panel and agents.
- Roles managed in Keycloak or in root's role file, not in KOVAL's SQLite.
- Agents and CI authenticate without prompts.
- One way in. The one exception is local break-glass, for when the provider is broken.

## Components

```
  human CLI ──device flow──▶ Keycloak ◀──client credentials── agent / CI
      │                        │  ▲
      │ Bearer JWT             │  │ OIDC login (browser, Google broker)
      ▼                        │  │
  KOVAL server (resource server: verifies JWT via JWKS)
      ▲
      │ Bearer JWT (per OxiUI session)
  OxiUI App Server (panel)
```

### KOVAL server = OIDC resource server

- Configuration (env): `KOVAL_OIDC_ISSUER` (the issuer address; required, the server does not start without it),
  `KOVAL_OIDC_AUDIENCE` (client id of the KOVAL API). `KOVAL_AUTH_MODE` is empty or `oidc`; the values `legacy` and
  `both` of earlier versions stop the server with a sentence that says what to set. The provider is not asked at
  start, so the server runs, and break-glass works, while the provider is down.
- JWKS fetched from the issuer's discovery document, cached, refreshed on
  unknown `kid` (rate-limited, so a flood of bogus `kid`s cannot make KOVAL
  hammer Keycloak).
- Checks: signature, `iss` exact match, `aud` contains the KOVAL audience,
  `exp`/`nbf` with a 60-second clock skew, `alg` equal to the one algorithm of
  this provider (`ES384`; `RS256` only where the role file says so; never
  `none` or HS*), no `crit` in the header, `typ` is `Bearer` when present, and `azp`
  must be present and one of the allowed clients (`KOVAL_OIDC_CLIENTS`,
  `KOVAL_OIDC_SERVICE_CLIENTS`).
- Identity: `sub` (stable Keycloak user id) together with the issuer identifies
  the principal; each such pair has its own row, which ownership checks (`GET /build/:id/log` etc.),
  quotas and rate limits use. `preferred_username` is display only, never used
  for authorization.

### Roles → KOVAL scopes

Keycloak client roles on the `koval-api` client (read from the token's
`resource_access`; realm roles are not read). Each role implies the one above it:

| Keycloak role   | KOVAL permission                                                   |
|-----------------|--------------------------------------------------------------------|
| `koval-read`    | read own builds, logs, artifacts, job list, webhook list           |
| `koval-build`   | submit builds, create webhooks, upload PGO profiles (implies read) |
| `koval-admin`   | read any job by id, list all jobs (under `/admin`, [api.md](api.md#things-of-others-admin)), cancel any job, list, block and restore accounts (implies build) |

Planned for `koval-admin`: users' quotas, sandbox health, images, cache
management (not implemented yet).

Rate limits stay in KOVAL, keyed by the principal row of the `sub` and the program (`azp`). A token
without any KOVAL role gets `403` `KV-A0003`; a bad token gets `401`. The
per-endpoint role table is in [api.md](api.md#authentication).

### Human CLI: device authorization grant (RFC 8628)

`koval login` asks Keycloak for a device code, prints the URL and user code,
polls the token endpoint, and stores the
refresh token in the user's config dir with mode 0600. Works headless and over
SSH. `koval logout` revokes it. In agent mode `koval login` never waits for a
human: it fails with a clear code unless a non-interactive source is set.

#### Issuer discovery

The server publishes `GET /auth/config` (unauthenticated, no secrets):
`{"schema":1,"mode":"oidc","issuer":<string>,"audience":"koval-api","cli_client_id":"koval-cli"}`.
When `KOVAL_OIDC_ISSUER` is not set, the CLI uses a manually stored issuer
(`koval config set-issuer`) and otherwise this endpoint, caching the result in
its config file. Rules: the issuer must be https (http only on loopback), the
same rule the server applies at startup; the CLI prints the issuer before login;
an env var or manual value always wins; a discovered issuer that differs from
the cached one is refused (`KV-A0015`) unless `koval login --accept-new-issuer`,
because a changed issuer can mean a compromised server redirecting logins.

### Agents and CI: service accounts (client credentials)

A confidential Keycloak client per agent/CI pipeline with only the roles it
needs. A service account has the rights of its roles up to `koval-build`, also with `koval-admin`, until a role
file says more. CLI reads `KOVAL_OIDC_CLIENT_ID` and the secret from
`KOVAL_OIDC_CLIENT_SECRET_FILE` (a file, not an env value, so it does not
leak into process listings or child environments). Short-lived access tokens
are fetched automatically; zero prompts.

In the CLI all sources sit behind one `TokenSource` interface (`KOVAL_TOKEN`,
service account, device flow); the lookup order is in
[cli.md](cli.md#7-authentication-token-sources-and-keycloak-login).

### Panel (OxiUI App Server)

The OxiUI App Server is a separate process. For a terminal over SSH a browser
redirect is impossible, so the default is the same device flow: the session
shows a URL and code, the user confirms on any device, the App Server keeps
the user's tokens per session and calls KOVAL with them. Device flow is the single path for
all OxiUI clients (SSH, browser, native GUI); in web sessions the App Server
may additionally ask the client to open `verification_uri_complete`.

Rules for the App Server (agreed with the OxiUI maintainers):

- Access and refresh tokens live only in the App Server, in a
  `session_id → token` map. They never go into a state patch, because
  everything in a patch is rendered to the client.
- A failed session lookup is an error. There is never a fallback to "the last
  session" or "all sessions".
- Authenticated and anonymous screens are switched by the App Server alone
  (`is_authenticated`); the client cannot set reserved or auth state.
- A 404 on a push means the session is gone: drop its tokens.
- Keycloak tokens are never stored in client local storage. At most a
  short-lived, revocable, opaque KOVAL handle for resuming a session.
- If authorization code + PKCE is ever used: `state` per request, bound to the
  `session_id`, single use, 10-minute TTL.
- Live build logs: the App Server subscribes to KOVAL's event stream
  (`GET /build/{id}/log/stream`, `api.md` 3d) and pushes a ring buffer of recent lines in
  batches, a few times per second, only to sessions watching that build.

### Google login

Google is configured as an identity provider (broker) in Keycloak. The OAuth
client is registered in Google Cloud by the operator; its secret lives only in
Keycloak's configuration, never in this repository or in example env files.
Google requires HTTPS redirect URIs except for `localhost`, so remote users
need a public hostname with TLS in front of Keycloak.

## Post-quantum note

KOVAL's signature policy is post-quantum (see `provenance.md`). As of
December 2026 no released Keycloak signs tokens with ML-DSA: the realm keys
are RSA, ECDSA or EdDSA. Tracking: keycloak/keycloak issues #43692 (ML-DSA in
OIDC/OAuth) and #44143 (issuing and verifying tokens with ML-DSA); RFC 9964
registers ML-DSA algorithm names for JOSE. Until that ships, access tokens are
signed classically (ES384) and kept short-lived; they are
session credentials, not long-term signatures. Provenance signatures on
artifacts stay ML-DSA-87 + SLH-DSA. Without a role file only `ES384` is taken
(ML-DSA is a marked extension point), so enabling ML-DSA tokens needs a code change as well. TLS in front of Keycloak and KOVAL should use a hybrid
key exchange with ML-KEM; the settings are in [install.md](install.md#key-exchanges-in-the-web-server).

Owner decision 2026-12-18: classical token signatures only on **P-384
(ES384)**, with **fast key rotation**, until Keycloak ships ML-DSA. The NSA
advisory of December 2026 lists curves other than P-384/P-521 and EdDSA among
algorithms to inventory; public commentary reads it as 256-bit curves (P-256,
Curve25519/Ed25519) being likely weakened, while no public break exists.
`deploy/keycloak/rotate-keys.sh` (hourly timer) therefore:

- keeps exactly one active generated P-384 signing key, replaced every
  6 hours (`ROTATE_EVERY`);
- keeps the previous key passive (verify only) for one hour (`GRACE`, longer
  than the 5-minute access-token lifetime), then deletes it;
- disables every other signing provider (Keycloak's default RSA-2048, any
  P-256 or EdDSA key) and the RSA-OAEP encryption key.

KOVAL's verifier accepts only `ES384` from this Keycloak (later `ML-DSA-*`) and refetches the
JWKS on an unknown `kid`, so rotation needs no restart. The device flow uses
PKCE (S256), which the `koval-cli` client requires. The realm template sets
access tokens to 5 minutes, device codes to 10 minutes and ES384 as the
default signature algorithm.

## Implementation notes

Server environment:

| Variable | Default | Meaning |
|---|---|---|
| `KOVAL_AUTH_MODE` | empty | empty or `oidc`; anything else stops the server |
| `KOVAL_ROLE_MAP` | none | full path of the [role file](roles.md); with it the lines below but the issuer do not count |
| `KOVAL_OIDC_ISSUER` | none (required without a role file) | issuer address (a Keycloak realm URL); https, or http on loopback only |
| `KOVAL_OIDC_AUDIENCE` | `koval-api` | required `aud` |
| `KOVAL_OIDC_ALGS` | `ES384` | only ES384; RS256 is switched on in the role file, for one provider |
| `KOVAL_OIDC_CLI_CLIENT` | `koval-cli` | the CLI's client id at the provider, announced by `GET /auth/config` |
| `KOVAL_OIDC_CLIENTS` | the CLI client and `koval-panel` | allowed `azp` |
| `KOVAL_OIDC_SERVICE_CLIENTS` | empty | extra `azp` values for service-account clients |
| `KOVAL_OIDC_ROLE_CLIENT` | `koval-api` | client whose `resource_access` roles are read |

Algorithm policy: 256-bit curves (ES256/P-256, EdDSA/Ed25519) are treated as
broken (see `provenance.md`, trust levels). A configuration that lists them
fails at startup ("256-bit curves are not accepted; use ES384"), `none` and
`HS*` are refused, and P-256/Ed25519 keys in a JWKS are ignored. ML-DSA-44/65/87
(RFC 9964 names) are a marked extension point in `parse_alg`, not implemented.
Any other algorithm name is rejected as unsupported. Signatures are checked in
`core/server/src/jwt.rs` over the library `ring`.

CLI environment: `KOVAL_OIDC_ISSUER`, `KOVAL_OIDC_CLIENT_ID` and
`KOVAL_OIDC_CLIENT_SECRET_FILE` (service account), `KOVAL_OIDC_SESSION` (path of
the stored login; default `oidc-session.json` next to the config file).

## Break-glass: when the identity provider is broken

Nobody can sign in while the provider is down or misconfigured. On the server host, somebody with access to the
database makes a short-lived administrator token; no HTTP route does this and the provider is not asked:

```bash
sudo /usr/local/lib/koval/koval-server admin break-glass --ttl 1h
export KOVAL_TOKEN=$(sudo cat /srv/koval/db/break_glass_token)   # then use koval as usual
```

At a terminal the command shows a red frame and asks before it does anything: [emergency.md](emergency.md). The default
lifetime is 1 h, the maximum 24 h. A new one revokes the earlier one. The secret is written to
`break_glass_token` in the database directory with mode 0600 and printed only with `--print`. The panel does not
take it.

- JWKS is fetched lazily from the discovery document and refetched on an
  unknown `kid`, at most once per 30 s for the whole process. Tokens with a
  disallowed `alg` or no `kid` never cause a fetch. Known keys are asked for again after 10 minutes; without an
  answer the last ones are used for up to an hour. Redirects are not followed; `jwks_uri` must be https. A code or
  pass ends when a token issued later comes without the build role.
- Each `sub` is a row in `tokens` (new nullable `subject` column and
  `oidc_admin`, additive migration), so jobs, webhooks and rate limits keep
  their integer owner key. One row per issuer and subject, with its written kind; what a request may do is
  computed from its token alone, the row gives no rights. `GET /admin/tokens` lists them; revoking one (`DELETE /admin/tokens/:id`) blocks the user
  and `POST /admin/tokens/:id/restore` unblocks them (see [api.md](api.md#d-restore-a-keycloak-principal)).
  Blocking also cancels the user's jobs and deactivates their webhooks; unblocking
  brings neither back (see [api.md](api.md#c-revoke-a-bearer-token)).
  `GET /whoami` returns `sub` (`legacy:<id>` for break-glass).
- Which routes need which role is listed in [api.md](api.md#authentication).
  A valid token without enough role gets 403 `KV-A0003`.
- CLI: `koval login` / `koval logout`, service account via
  `KOVAL_OIDC_CLIENT_ID` and `KOVAL_OIDC_CLIENT_SECRET_FILE`, with the
  settings and token order described in [cli.md](cli.md#7-authentication-token-sources-and-keycloak-login).

## Upgrading an installation that used API tokens

Run `deploy/setup.sh` of the new version **before** replacing the server program
(`deploy/systemd/install-service.sh` refuses to replace it over settings the new server would not start with). The
wizard installs Keycloak or takes your provider, and switches the server only after an administrator has really set up
a second factor; until then the old sign-in stays.

At its first start the new server switches off every API token in the database: their waiting jobs end `cancelled` and
their webhooks are deactivated. Nothing is deleted. Jobs, logs, results and provenance of those owners (`legacy:<id>`)
stay readable for an administrator (`koval job list --all`). A person starts with an empty cache of their own and
registers webhooks again. A file `admin_token` in the database directory is dead and can be deleted.

## A provider of your own

The server takes any OpenID Connect provider that offers all of this:

- an issuer address (https, or http on loopback) with a discovery document and JWKS;
- tokens that are JWTs signed with **ES384** (P-384), or with **RS256** where the [role file](roles.md) says so: no other
  algorithm is accepted;
- the device authorization grant, for `koval login` and the panel;
- a public client for the CLI (`KOVAL_OIDC_CLI_CLIENT`, default `koval-cli`) and, for the panel, one for it;
- in the access token: `aud` with KOVAL's audience, `azp` with the client id, and the roles where Keycloak puts them,
  `resource_access.koval-api.roles`.

A provider that does the last point otherwise, or knows no roles at all, needs a [role file](roles.md). Without one it can sign
people in, but **nobody gets any role** (every request answers 403), the administrator included.

## Tests

Implemented (`core/server/src/oidc_tests.rs`): JWT verification against a local
in-process identity provider with a test JWKS (no Keycloak needed), covering
valid and invalid tokens, role mapping and the algorithm policy; with a role file (`role_tests.rs`): RS256, tokens in the
shapes of Google and Microsoft, and a file that changes while the server runs.

Planned: mutation checks that disable each validation in turn, and an
integration test against a real Keycloak in a disposable container, gated and
opt-in.

## Open questions

- Public hostname and TLS for Google login through Keycloak.
- A production-grade Keycloak (a real database instead of the dev file store,
  not `start-dev`).

Decided (see [roadmap.md](roadmap.md)): Keycloak runs next to Koval, starts and
stops with it and is reachable only locally; classical token signatures are
accepted until Keycloak ships ML-DSA, on P-384 with fast rotation.

## The login pages (theme `koval`)

`deploy/keycloak/themes/koval/` gives Keycloak's login pages KOVAL's mark, colours and words, in English and Polish,
light and dark. It extends Keycloak's own `keycloak.v2` theme and copies no template: colours come from
`docs/brand/tokens.json` (`docs/brand/build.py` writes `css/koval-tokens.css`), the rest is one CSS file, the messages,
and a small script that connects labels and errors with their fields for screen readers.

- `compose.yaml` mounts it, `install.sh` copies it, and `realm-koval.json` selects it for a **new** realm.
- An **existing** realm gets it from `use_koval_theme(kc)` in `deploy/keycloak/theme.py`: it checks that Keycloak has the
  theme, adds English and Polish to the realm's languages, and can run repeatedly. A Keycloak that was running before
  the update must be restarted first (`systemctl restart koval-keycloak`), so that it gets the new mount.
- To go back, set the realm's login theme to `keycloak.v2` in the admin console.
- After an update of Keycloak, look at every page again: the CSS relies on the class names of its templates.
- The messages for a locked account must stay equal to those for a wrong password or code; a different text would tell a
  stranger that the account exists.

## Deployment (repo vs. installation)

`deploy/setup.sh` installs all of this and creates the first administrator ([install.md](install.md)).

- Repository (`deploy/keycloak/`): definitions only, no secrets: `compose.yaml`
  (image pinned by digest), `realm-koval.json` (realm template: roles, clients
  `koval-api`, `koval-cli`, `koval-panel`; no client secrets), `setup.sh`.
- Installation (`${KOVAL_DATA_DIR}/keycloak/`, e.g. `/srv/koval/keycloak`):
  `data/` (Keycloak database), `keycloak.env` (bootstrap admin password, mode
  600), later the Google identity-provider secret. Never committed.
- General rule: the repo holds code and definitions; `KOVAL_DATA_DIR` holds
  everything created at run time (state, keys, logs, tokens); scratch space is
  disposable. Paths are passed by variable; docs use `/srv/koval` as example.
- Keycloak listens on `127.0.0.1:8180` only, with a 512 MiB heap and one CPU.
  The compose file runs it in `start-dev` mode with a file database: fine for
  a single host behind the local-only listener, not yet a production setup.
  Self-registration creates accounts without any KOVAL role; an admin grants
  `koval-read`/`koval-build`.
- `deploy/keycloak/install.sh` (root) installs `koval-keycloak.service`
  (`PartOf=koval.service`; a `koval.service` drop-in pulls it in), so
  Keycloak starts and stops together with KOVAL. Compose files are copied to
  a root-owned directory; root never runs files from the checkout at service
  time.
- On a host that runs timing measurements, `deploy/keycloak/pause-watch.sh`
  freezes the container (`docker compose pause`) while the measurement lock
  (`KOVAL_PAUSE_LOCK`) is held and unpauses it afterwards. It also needs
  `KOVAL_DATA_DIR`; `KOVAL_PAUSE_FLAG` (optional file whose presence also means
  "measuring") and `KOVAL_PAUSE_EVERY` (seconds between looks, default 30) are
  optional.
