# The role file: who may do what

Without this file KOVAL reads three role names from a Keycloak token ([auth-keycloak.md](auth-keycloak.md)). With it,
any OpenID Connect provider will do, Google and Microsoft included, and roles of your own beside the three built-in ones.

The file belongs to root. The server only reads it; no route, no panel and no mail can change it.

| Example | For |
|---|---|
| [role-mapping.example.json](../core/server/src/rolemap/testdata/role-mapping.example.json) | a provider that puts roles into its tokens (the shape of Keycloak), own roles, a service |
| [role-mapping.google.example.json](../core/server/src/rolemap/testdata/role-mapping.google.example.json) | Google, which knows no roles: people are listed by their number |

Both are files that the server's tests read. Copy one, change it, then:

```bash
sudo install -o root -g koval -m 0640 roles.json /etc/koval/roles.json
# in /etc/koval/server.env:  KOVAL_ROLE_MAP=/etc/koval/roles.json
# Would the server start with its settings now?
sudo systemd-run --pipe --wait --uid=koval --property=EnvironmentFile=/etc/koval/server.env /usr/local/lib/koval/koval-server --check-config
sudo systemctl restart koval
```

`KOVAL_OIDC_ISSUER` may then go; if it stays, it must name the same issuer. The other `KOVAL_OIDC_*` settings of the
server no longer count, and the server says so at start.

## What stands in it

`"schema": 1`, your own `roles`, and `providers`: a list that holds exactly one entry in this version. An unknown field, a
name that stands twice or an unknown role is an error with its line, never a guess.

| Field of a provider | Meaning | Without it |
|---|---|---|
| `issuer` | the issuer exactly as in the token's `iss`, a last slash included | required |
| `audience` | what the token's `aud` must hold; not the name of a program | required, except with `"token": "id"` |
| `sign_in_algs` | what this provider signs with: `["ES384"]` or `["RS256"]`, never both | `["ES384"]` |
| `token` | `access`, or `id` for a provider whose access tokens cannot be read (Google) | `access` |
| `roles_at`, `client_at`, `subject_at` | the way to the list of roles, to the program and to the person's number in the token, one name per step | Keycloak's places; `["azp"]`; `["sub"]` |
| `subject_never_reused` | `true`: you know that your provider never gives this number to another person; needed beside any `subject_at` but the provider's own (`sub`, at Microsoft `oid`) | only the provider's own number |
| `map` | `provider_role` → `koval_roles` | nobody gets a role from the token |
| `people` | `subject` → `koval_roles`, with a `note` for you | |
| `clients` | the programs people use, each with a `ceiling`; `koval-cli` and `koval-panel` may have another `id` at the provider and be a `protected_place` | required |
| `services` | programs without a person: `client` and `subject`, both must fit | none |

- **One person may have several roles,** in `people`, through `map`, or both. Their rights add up. There are no roles that
  take something away: to give less, take a role out.
- **People are known by a number, not by a name.** OpenID Connect promises only for `sub` that it is one person for ever.
  E-mail addresses, user names and telephone numbers are refused as `subject_at` whatever else the file says: they change
  and get other owners. For another claim, such as an employee's number, write `"subject_never_reused": true`; the server
  repeats at each start that this is your promise.
- **A role of your own** is a list of actions, `"allow": ["self.read", "job.read:all", "audit.read"]`. `:own` is one's own
  things, `:all` everybody's. `GET /whoami` shows the actions a request really has.
- **An action of a plugin** can stand there too, without a scope: `"doctor.report.read"`, beside `plugin.read`, which every address of a
  plugin needs ([api.md](api.md#the-interface-of-a-plugin)). It counts only while a plugin that has it is enabled; the server cannot tell at its start
  and says so for each. Through a program with a lower ceiling than `koval-admin` only what was also given to a built-in role within that ceiling counts.
  The three built-in roles get such actions from the administrator who consents to the plugin, and only there.
- **Things of others stand apart.** `:all` counts only at the addresses under `/admin/`
  ([api.md](api.md#things-of-others-admin)) and in `koval` only with `--all`. Everywhere else an administrator, too, sees
  and touches only their own things. Someone with the role `auditor` above reads the status and the log of every build,
  but does not get its programs (`artifact.read:all`) and cannot stop it (`job.cancel:all`).
- **Accepting a known vulnerability is a right of its own**, `guard.allow:own`, or `guard.allow:all` for everybody's builds
  ([guard.md](guard.md#accepting-an-advisory-for-a-time)). Of the built-in roles only `koval-admin` has it. A role that adds it to
  building: `"accepter": {"allow": ["guard.allow:own"]}`, given beside `koval-build`; the program needs the ceiling `koval-admin`, as
  `koval-cli` and `koval-panel` have. With the role, what the person accepted ends too.
- **The ceiling** of a program cuts every role: without one it is `koval-build`. More than that is only for `koval-cli` and
  `koval-panel`, and for a service where root writes it. A service named without a `ceiling` can only build, whatever role
  the provider gives it. A service never does a dangerous act, such as unblocking somebody, and never makes codes or
  invitations. With the ceiling `koval-admin` it does an administrator's ordinary work, and that includes seeing and
  closing requests for access and withdrawing invitations.
- **A program that signs in for itself** (client credentials) is never a person: it must stand in `services`. Leave
  service accounts switched off at the provider for `koval-cli` and `koval-panel`.
- **RS256 is a weaker signature** than ES384; the server says so at each start. The key must be RSA of 2048 to 8192 bits.
  Google and Microsoft offer nothing else. It counts for signing in only: programs and plugins are signed otherwise.

## Google

`"token": "id"`, `"sign_in_algs": ["RS256"]`, and people in `people`. The number is `sub`; an e-mail address is not taken,
because it can get another owner. Everybody with a Google account can sign in and gets no right and no account here
until root writes their number into the file. Give each KOVAL server clients of its own at Google: a token made for a
client opens every server that takes this client.

## Microsoft

The issuer is `https://login.microsoftonline.com/TENANT-GUID/v2.0` of your own tenant, never `common`. `"audience"` is the GUID
of the registered API with tokens of version 2, `"roles_at": ["roles"]`, `"client_at": ["azp"]`, and `"subject_at": ["oid"]` is
required, because Microsoft's `sub` is another one for each program. Tested with made-up tokens in the documented shape, not
yet with a real tenant.

## Check, then load

```bash
sudo systemd-run --pipe --wait --uid=koval --property=EnvironmentFile=/etc/koval/server.env \
  /usr/local/lib/koval/koval-server admin roles check /path/to/the/draft.json
```

runs with the settings of the server (a file it can read is needed) and shows what the draft changes compared with the file the server is set to (lines that give more are red and begin with
`!`), then the rights of each line with the role each comes from. The exit code is 0 for a good file, 1 for a refused
one. Roles that the provider adds in a token are not known there.

The server reads the file at its start, or when it is told to:

```bash
sudo systemctl reload koval.service
sudo journalctl -u koval -n 40
```

The log says what changed (`WARN`), or why the file was not taken (`ERROR`); then **the roles of before stay in force**. Under
another service manager send SIGHUP to the server's own process only: `git` and `cargo` that it has started would end. A server that was started without a role file says so and
needs a restart. A dedicated command that also shows the answer is planned.

**A role taken away at the provider** is seen when the person comes with a token issued after that. From then on every token
issued earlier has at most the rights of the newest one, and in any case its own things to read; the answer says "a newer
sign-in of yours came without this right". Before that an old token goes on until it ends (5 minutes at our Keycloak, 60
to 90 minutes at Microsoft; at Google the roles stand in this file, and a change of it counts at once). To end everything at once, block the account.

*Two programs signed in at once* do not disturb each other as long as both tokens bring the same roles; the ceiling of a
program does not count. If your provider puts fewer roles into the tokens of one program (Keycloak: "Full scope allowed" switched
off), each new sign-in of that program limits the older ones of the same person until these are renewed. Give such a program a lower
`ceiling` here instead. Roles from `people` and `services` have no age: only the file counts for them. A provider that sends no
time of issue (`iat`) gives no such protection.

What a new file changes counts from the next request:

- A request that is being answered, and a build that waits or runs, goes on. An administrator's open live log of somebody
  else's build ends with the token it was opened with.
- With the same issuer and algorithm the provider's keys stay. Otherwise all keys are thrown away and asked for anew.
- Install codes, passes and invitations of a person end when they next come and the role is gone. Somebody who never
  comes back keeps an open invitation for up to 7 days; it gives no right. To end everything at once, block the account.
- With another `issuer` or `subject_at` nobody is who they were: all open codes and invitations of the people of before end
  at once. Their jobs stay, and only administrators see them. After a *restart* the server sees only that the issuer is
  another one: change `subject_at` in a running server, or withdraw open codes and invitations first.

## When the server does not start

A configured file that is missing, broken, not root's or writable by others stops the start. So does a file in which **no
line of `map` or `people` gives `koval-admin`**: nobody could administer the server. Add your own number to `people`:

```json
{"subject": "YOUR-NUMBER", "koval_roles": ["koval-admin"], "note": "me"}
```

You see your number when you sign in without a role ([`GET /access/request`](api.md#requests-for-access)), and in the provider's
own administration. In the same way at least one of `koval-cli` and `koval-panel` must have the ceiling `koval-admin`.
`koval-server --check-config` tells before a restart whether the server would start. KOVAL cannot see whether
anybody *holds* a role that `map` names; if nobody does, `server admin break-glass` lets you in for at most 24 hours
([auth-keycloak.md](auth-keycloak.md#break-glass-when-the-identity-provider-is-broken), [emergency.md](emergency.md)).

## From an older version

Accounts of a version before 2026-12-25 have no issuer yet. Start the new version **once with the settings you had**, so that
they are bound to the provider they come from, and switch to the role file afterwards. Otherwise they are bound to whatever
issuer the file names (with another `subject_at` than `sub`: to none, and their owners begin with a new account).

## Somebody asks for access

An administrator makes an invitation password and gives it to one person. That person signs in, types it, and the
administrators see a request with the number, by mail if a mail server is set (`KOVAL_SMTP_HOST` in `server.env`). The
request holds a line for `people` with an empty list of roles, which the server refuses until root writes a role into it.
Asking gives no right, and KOVAL gives no role by itself. The routes are in [api.md](api.md#requests-for-access).

| Who | In the panel | With `koval` |
|---|---|---|
| The administrator invites | `More`, `Access`, `Invitations` | `koval admin access invite --label "for Eve"` |
| The person asks | signs in; the panel has one screen for them | `koval login`, `koval access request` |
| The administrator looks | a line above the builds, or `More`, `Access` | `koval admin access requests` |
| Root gives the role | | writes the line with a role into the role file, [checks and loads it](#check-then-load) |
| The person goes in | `Look again` | any command |

A server without a role file takes roles from the tokens: then give the role at the provider. The request closes by itself when the
person comes with a role.
